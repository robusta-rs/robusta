// Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/crates/oxc_formatter/src/print/array_element_list.rs

use robusta_allocator::Vec;
use robusta_ast::Expression;
use robusta_formatter_core::GroupId;
use robusta_span::{GetSpan, Span};
use robusta_syntax::operator::UnaryOp;

use crate::ast_nodes::{AstNode, AstNodeListElement};
use crate::formatter::prelude::*;
use crate::formatter::separated::format_list_entry;
use crate::utils::list_rows::{RowEntry, element_separator, write_filled_row, write_rows};

/// How an array initializer lays out its elements where it breaks.
#[derive(Clone, Copy)]
pub enum ArrayLayout {
    /// Each element on its own line.
    OnePerLine,
    /// As many elements to a line as fit.
    Fill,
    /// The source's rows of this many elements, each row on its own line.
    Rows(usize),
}

pub struct ArrayElementList<'a, 'b, T> {
    elements: &'b AstNode<'b, 'a, Vec<'a, T>>,
    group_id: GroupId,
    layout: ArrayLayout,
}

impl<'a, 'b, T> ArrayElementList<'a, 'b, T> {
    pub fn new(
        elements: &'b AstNode<'b, 'a, Vec<'a, T>>,
        group_id: GroupId,
        layout: ArrayLayout,
    ) -> Self {
        Self { elements, group_id, layout }
    }
}

impl<'a, 'b, T: AstNodeListElement> Format<'a, JavaFormatContext<'a>>
    for ArrayElementList<'a, 'b, T>
where
    AstNode<'b, 'a, T>: Format<'a, JavaFormatContext<'a>>,
{
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let count = self.elements.len();
        let comma = token(",");
        let trailing_comma = if_group_breaks(&comma).with_group_id(Some(self.group_id));
        soft_line_break().fmt(f);
        match self.layout {
            ArrayLayout::OnePerLine => {
                let mut join = f.join_nodes_with_soft_line();
                for (index, node) in self.elements.iter().enumerate() {
                    join.entry(
                        node.span(),
                        &format_once(|f| {
                            format_list_entry(node).fmt(f);
                            if index + 1 < count {
                                ",".fmt(f);
                            } else {
                                trailing_comma.fmt(f);
                            }
                        }),
                    );
                }
            }
            ArrayLayout::Fill => write_filled(
                f,
                count,
                |f, index| f.lines_before(self.elements[index].span()) > 1,
                |f, index| self.elements.get(index).expect("element").fmt(f),
                &trailing_comma,
            ),
            ArrayLayout::Rows(width) => {
                let end = self.elements.parent().span().end;
                let entries = RowEntry::format_all(self.elements, width, end, f);
                write_rows(f, width, &entries, |f, _, row| write_filled_row(f, row, true));
            }
        }
    }
}

/// Writes `count` elements with `element`, as many to a line as fit, and
/// `trailing_comma` after the last. A blank line stays before an element
/// where `blank_before` tells the source has one, and breaks the list.
pub fn write_filled<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    count: usize,
    blank_before: impl Fn(&JavaFormatter<'_, 'a>, usize) -> bool,
    element: impl Fn(&mut JavaFormatter<'_, 'a>, usize),
    trailing_comma: &dyn Format<'a, JavaFormatContext<'a>>,
) {
    let mut filler = f.fill();
    for index in 0..count {
        filler.entry(
            &format_with(|f| element_separator(blank_before(f, index)).fmt(f)),
            &format_with(|f| {
                element(f, index);
                if index + 1 < count {
                    ",".fmt(f);
                } else {
                    trailing_comma.fmt(f);
                }
            }),
        );
    }
    filler.finish();
}

pub fn can_concisely_print_array_list<'e, 'a: 'e>(
    span: Span,
    elements: impl Iterator<Item = Option<&'e Expression<'a>>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    let comments = f.comments().unprinted_comments();
    let mut comments_iter = comments.iter().peekable();
    let mut elements = elements.peekable();
    let first_start =
        elements.peek().copied().flatten().map_or(span.end, |element| element.span().start);
    for element in elements {
        match element {
            Some(Expression::IntLiteral(_) | Expression::FloatLiteral(_)) => {}
            Some(Expression::Unary(unary)) => {
                while comments_iter
                    .peek()
                    .is_some_and(|comment| comment.span.start < unary.span.start)
                {
                    comments_iter.next();
                }
                if !matches!(unary.op, UnaryOp::Plus | UnaryOp::Minus)
                    || !matches!(
                        &unary.operand,
                        Expression::IntLiteral(_) | Expression::FloatLiteral(_)
                    )
                    || comments_iter
                        .peek()
                        .is_some_and(|comment| comment.span.start < unary.span.end)
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    // A line comment before the first element ends the `{`'s line or takes
    // a line of its own.
    !comments
        .iter()
        .skip_while(|comment| comment.span.start < first_start)
        .take_while(|comment| comment.span.start < span.end)
        .any(|comment| comment.is_line() && !comment.preceded_by_newline())
}
