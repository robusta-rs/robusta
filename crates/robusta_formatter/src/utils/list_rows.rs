//! The rows the source lays a list out in, read by column as
//! google-java-format reads them, and the lines a list kept in rows prints.

use std::mem::{Discriminant, discriminant};

use robusta_allocator::Vec;
use robusta_ast::{Comment, Expression};
use robusta_formatter_core::{FormatElement, text_width};
use robusta_span::{GetSpan, Span};
use robusta_syntax::identifier::is_horizontal_whitespace_char;

use crate::ast_nodes::impls::ast_nodes::format_node_leading_comments;
use crate::ast_nodes::{AstNode, AstNodeListElement};
use crate::formatter::prelude::*;
use crate::formatter::trivia::FormatTrailingComments;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;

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

/// An element of a list kept in rows, formatted once, so that each layout
/// of the list can write it.
pub struct RowEntry<'a> {
    /// Whether the source has a blank line before the element.
    pub blank_before: bool,
    /// The comments before an element that starts a row, which stay outside
    /// the row's indent.
    pub leading_comments: Option<FormatElement<'a>>,
    /// The element, with the comments after it unless it ends a row.
    pub element: Option<FormatElement<'a>>,
    /// The comments on its line after an element that ends a row.
    pub comments_on_line: Option<FormatElement<'a>>,
    /// Whether a line comment ends the row's line after the element.
    pub line_comment_after: bool,
    /// The comments on later lines after an element that ends a row, which
    /// stay outside the row's indent.
    pub comments_after: Option<FormatElement<'a>>,
}

/// The elements of a list kept in rows: `count` of them in rows of `width`,
/// where the comments after the last end before `end`.
#[derive(Clone, Copy)]
pub struct Rows {
    pub count: usize,
    pub width: usize,
    pub end: u32,
}

impl<'a> RowEntry<'a> {
    /// The entries of `elements` in rows of `width`. The comments after the
    /// last end before `end`.
    pub fn format_all<'b, T: AstNodeListElement>(
        elements: &'b AstNode<'b, 'a, Vec<'a, T>>,
        width: usize,
        end: u32,
        f: &mut JavaFormatter<'_, 'a>,
    ) -> std::vec::Vec<Self>
    where
        AstNode<'b, 'a, T>: Format<'a, JavaFormatContext<'a>>,
    {
        let rows = Rows { count: elements.len(), width, end };
        elements
            .iter()
            .enumerate()
            .map(|(index, element)| Self::format(&element, &element, index, rows, f))
            .collect()
    }

    /// The entry of `element`, at `index` of the `rows`, printed as `content`.
    pub fn format<T: GetSpan>(
        element: &AstNode<'_, 'a, T>,
        content: &impl Format<'a, JavaFormatContext<'a>>,
        index: usize,
        rows: Rows,
        f: &mut JavaFormatter<'_, 'a>,
    ) -> Self {
        let Rows { count, width, end } = rows;
        let blank_before = index > 0 && f.lines_before(element.span()) > 1;
        let leading_comments = index
            .is_multiple_of(width)
            .then(|| {
                f.intern(&format_with(|f| {
                    format_node_leading_comments(element.parent(), element.span().start, f);
                }))
            })
            .flatten();
        if index % width != width - 1 && index + 1 != count {
            let element = f.intern(content);
            return Self {
                blank_before,
                leading_comments,
                element,
                comments_on_line: None,
                line_comment_after: false,
                comments_after: None,
            };
        }
        // A row ends here, and a line break always follows it, so a line
        // comment on its line need not break the row.
        let (enclosing, following) = if index + 1 == count {
            (Span::new(element.span().start, end), 0)
        } else {
            (element.enclosing_span(), element.following_span_start())
        };
        let span = element.span();
        let element = f.intern(&format_once(|f| {
            format_content_without_comments_after(content, span.end, f);
        }));
        let comments = f.comments().get_trailing_comments(enclosing, span, following);
        let on_line = comments.iter().take_while(|comment| !comment.preceded_by_newline());
        let (on_line, after) = comments.split_at(on_line.count());
        let line_comment_after = on_line.iter().any(Comment::is_line);
        let comments_on_line = f.intern(&FormatTrailingComments::Dangling(on_line));
        let comments_after = f.intern(&FormatTrailingComments::Dangling(after));
        Self {
            blank_before,
            leading_comments,
            element,
            comments_on_line,
            line_comment_after,
            comments_after,
        }
    }

    /// Writes the element with its comments.
    pub fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let comments = [&self.leading_comments, &self.element, &self.comments_on_line];
        for element in comments.into_iter().chain([&self.comments_after]).flatten() {
            f.write_element(element.clone());
        }
    }

    /// Writes the element and the comments on its line, without the comments
    /// outside the row's indent.
    pub fn write_in_row(&self, f: &mut JavaFormatter<'_, 'a>) {
        for element in [&self.element, &self.comments_on_line].into_iter().flatten() {
            f.write_element(element.clone());
        }
    }
}

/// Writes `entries` in rows of `width`, each row on its own line, with `row`
/// writing the entries of a row from the index of its first.
pub fn write_rows<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    width: usize,
    entries: &[RowEntry<'a>],
    row: impl Fn(&mut JavaFormatter<'_, 'a>, usize, &[RowEntry<'a>]),
) {
    for (index, entries) in entries.chunks(width).enumerate() {
        if index > 0 {
            if entries[0].blank_before { empty_line() } else { hard_line_break() }.fmt(f);
        }
        if let Some(comments) = &entries[0].leading_comments {
            f.write_element(comments.clone());
        }
        row(f, index * width, entries);
        if let Some(comments) = entries.last().and_then(|entry| entry.comments_after.as_ref()) {
            f.write_element(comments.clone());
        }
    }
}

/// Writes a row's `entries` as many to a line as fit, and indents the lines
/// after its first once more. A comma follows each entry, and the last only
/// with `comma_after_last`.
pub fn write_filled_row<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    entries: &[RowEntry<'a>],
    comma_after_last: bool,
) {
    indent(&format_with(|f| {
        let mut filler = f.fill();
        for (index, entry) in entries.iter().enumerate() {
            filler.entry(
                &element_separator(entry.blank_before),
                &format_with(|f| {
                    entry.write_in_row(f);
                    if comma_after_last || index + 1 < entries.len() {
                        ",".fmt(f);
                    }
                }),
            );
        }
        filler.finish();
    }))
    .fmt(f);
}

/// The line before a list element as many to a line as fit: a blank line
/// where `blank_before`, and otherwise a space or a line break.
pub fn element_separator(blank_before: bool) -> Line {
    if blank_before { empty_line() } else { soft_line_break_or_space() }
}
