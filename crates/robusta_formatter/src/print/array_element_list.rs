// Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/crates/oxc_formatter/src/print/array_element_list.rs

use robusta_allocator::Vec;
use robusta_ast::{Comment, Expression};
use robusta_formatter_core::{FormatElement, GroupId};
use robusta_span::{GetSpan, Span};
use robusta_syntax::operator::UnaryOp;

use crate::ast_nodes::impls::ast_nodes::format_node_leading_comments;
use crate::ast_nodes::{AstNode, AstNodeListElement};
use crate::formatter::prelude::*;
use crate::formatter::trivia::FormatTrailingComments;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;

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
                            node.fmt(f);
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
                let entries = RowEntry::format_all(self.elements, width, f);
                write_rows(f, width, &entries);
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

/// An element of a list kept in rows, formatted once, so that each layout
/// of the list can write it.
pub struct RowEntry<'a> {
    /// Whether the source has a blank line before the element.
    pub blank_before: bool,
    /// The comments before an element that starts a row, which stay outside
    /// the row's indent.
    pub leading_comments: Option<FormatElement<'a>>,
    /// The element, and after one that ends a row, the comments on its line.
    pub element: Option<FormatElement<'a>>,
    /// Whether a line comment ends the row's line after the element.
    pub line_comment_after: bool,
    /// The comments on later lines after an element that ends a row, which
    /// stay outside the row's indent.
    pub comments_after: Option<FormatElement<'a>>,
}

impl<'a> RowEntry<'a> {
    /// The entries of `elements` in rows of `width`.
    pub fn format_all<'b, T: AstNodeListElement>(
        elements: &'b AstNode<'b, 'a, Vec<'a, T>>,
        width: usize,
        f: &mut JavaFormatter<'_, 'a>,
    ) -> std::vec::Vec<Self>
    where
        AstNode<'b, 'a, T>: Format<'a, JavaFormatContext<'a>>,
    {
        let count = elements.len();
        elements
            .iter()
            .enumerate()
            .map(|(index, element)| {
                let blank_before = index > 0 && f.lines_before(element.span()) > 1;
                let leading_comments = (index % width == 0)
                    .then(|| {
                        f.intern(&format_with(|f| {
                            format_node_leading_comments(element.parent(), element.span().start, f);
                        }))
                    })
                    .flatten();
                if index % width != width - 1 && index + 1 != count {
                    let element = f.intern(&element);
                    return Self {
                        blank_before,
                        leading_comments,
                        element,
                        line_comment_after: false,
                        comments_after: None,
                    };
                }
                // A row ends here, and a line break always follows it, so a
                // line comment on its line need not break the row.
                let mut comments_after: &[Comment] = &[];
                let mut line_comment_after = false;
                let element = f.intern(&format_once(|f| {
                    format_content_without_comments_after(&element, element.span().end, f);
                    let comments = f.comments().get_trailing_comments(
                        element.enclosing_span(),
                        element.span(),
                        element.following_span_start(),
                    );
                    let on_line =
                        comments.iter().take_while(|comment| !comment.preceded_by_newline());
                    let (on_line, after) = comments.split_at(on_line.count());
                    FormatTrailingComments::Dangling(on_line).fmt(f);
                    line_comment_after = on_line.iter().any(Comment::is_line);
                    comments_after = after;
                }));
                let comments_after = f.intern(&FormatTrailingComments::Dangling(comments_after));
                Self { blank_before, leading_comments, element, line_comment_after, comments_after }
            })
            .collect()
    }

    /// Writes the element with its comments.
    pub fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        for element in
            [&self.leading_comments, &self.element, &self.comments_after].into_iter().flatten()
        {
            f.write_element(element.clone());
        }
    }
}

/// Writes `entries` in rows of `width`, each row on its own line, with a
/// comma after the last. A row that does not fit fills its lines, and
/// indents the lines after its first once more.
pub fn write_rows<'a>(f: &mut JavaFormatter<'_, 'a>, width: usize, entries: &[RowEntry<'a>]) {
    for (index, row) in entries.chunks(width).enumerate() {
        if index > 0 {
            if row[0].blank_before { empty_line() } else { hard_line_break() }.fmt(f);
        }
        if let Some(comments) = &row[0].leading_comments {
            f.write_element(comments.clone());
        }
        indent(&format_with(|f| {
            let mut filler = f.fill();
            for entry in row {
                filler.entry(
                    &element_separator(entry.blank_before),
                    &format_with(|f| {
                        if let Some(element) = &entry.element {
                            f.write_element(element.clone());
                        }
                        ",".fmt(f);
                    }),
                );
            }
            filler.finish();
        }))
        .fmt(f);
        if let Some(comments) = row.last().and_then(|entry| entry.comments_after.as_ref()) {
            f.write_element(comments.clone());
        }
    }
}

fn element_separator(blank_before: bool) -> Line {
    if blank_before { empty_line() } else { soft_line_break_or_space() }
}

pub fn can_concisely_print_array_list<'p, 'a: 'p>(
    span: Span,
    elements: impl Iterator<Item = Option<AstNode<'p, 'a, Expression<'a>>>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    let comments = f.comments().unprinted_comments();
    let mut comments_iter = comments.iter().peekable();
    let mut elements = elements.peekable();
    let first_start =
        elements.peek().copied().flatten().map_or(span.end, |element| element.span().start);
    for element in elements {
        match element.as_deref() {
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
