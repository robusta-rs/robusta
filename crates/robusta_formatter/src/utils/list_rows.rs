//! The rows the source lays a list out in, read by column as
//! google-java-format reads them.

use std::mem::{Discriminant, discriminant};

use robusta_ast::Expression;
use robusta_formatter_core::text_width;
use robusta_span::GetSpan;
use robusta_syntax::identifier::is_horizontal_whitespace_char;

use crate::formatter::prelude::*;

/// How many items each row holds where the source lays `items` out in rows,
/// each starting at the first item's column, with an item further right
/// continuing the row above it. Every row holds the same number of items, two
/// or more, except that the last of three or more rows can hold fewer. The
/// first items are all of one `kind`, and each later place has a kind that
/// more than half of the rows hold there.
///
/// At an indent width of 0 a row's wrapped lines would read as rows of their
/// own, so no list has rows.
pub fn list_row_width<T: GetSpan, K: Copy + PartialEq>(
    items: &[T],
    kind: impl Fn(&T) -> K,
    f: &JavaFormatter<'_, '_>,
) -> Option<usize> {
    let indent_width = f.options().indent_width;
    if indent_width.value() == 0 {
        return None;
    }
    let source = f.source_text().as_str();
    let column = |item: &T| {
        let before = &source[..item.span().start as usize];
        let indent = before.trim_end_matches(is_horizontal_whitespace_char);
        (indent.is_empty() || indent.ends_with(['\n', '\r']))
            .then(|| text_width(&before[indent.len()..], indent_width))
    };

    let (first, rest) = items.split_first()?;
    let first_column = column(first)?;
    let (mut width, mut rows, mut last_row) = (None, 1, 1);
    for item in rest {
        match column(item) {
            Some(column) if column < first_column => return None,
            Some(column) if column == first_column => {
                if *width.get_or_insert(last_row) != last_row {
                    return None;
                }
                rows += 1;
                last_row = 1;
            }
            _ => last_row += 1,
        }
    }
    let width = width?;
    if width < 2 || last_row > width || (rows == 2 && last_row < width) {
        return None;
    }

    let first_kind = kind(first);
    if items.iter().step_by(width).any(|item| kind(item) != first_kind) {
        return None;
    }
    (1..width)
        .all(|place| has_majority(items[place..].iter().step_by(width).map(&kind), rows))
        .then_some(width)
}

/// An expression's kind, as [`list_row_width`] compares it: a unary
/// expression reads as its operand, so `-1` is of the same kind as `1`.
pub fn expression_kind<'a>(expression: &Expression<'a>) -> Discriminant<Expression<'a>> {
    match expression {
        Expression::Unary(unary) => expression_kind(&unary.operand),
        expression => discriminant(expression),
    }
}

/// Whether one of `kinds` makes up more than half of `rows`.
fn has_majority<K: Copy + PartialEq>(kinds: impl Iterator<Item = K> + Clone, rows: usize) -> bool {
    // The Boyer-Moore vote finds the only kind that can.
    let mut candidate = None;
    let mut count = 0usize;
    for kind in kinds.clone() {
        if count == 0 {
            candidate = Some(kind);
        }
        count = if candidate == Some(kind) { count + 1 } else { count - 1 };
    }
    candidate.is_some_and(|candidate| kinds.filter(|&kind| kind == candidate).count() * 2 > rows)
}
