use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::formatter::trivia::{
    FormatTrailingComments, format_blank_line_after_bracket_comment, format_dangling_comments,
};
use crate::print::FormatWrite;
use crate::utils::statement_body::write_head_body_separator;
use robusta_ast::{
    AnnotationInterfaceBody, AnnotationInterfaceMember, Block, ClassBody, ClassMember, Comment,
    EnumBody, InterfaceBody, InterfaceMember, Statement,
};
use robusta_formatter_core::write;
use robusta_span::{GetSpan, Span};

/// A `{`-delimited body that [`format_head_body`] prints after its head.
pub trait Body: GetSpan {
    /// Whether the body has no entries.
    fn is_empty(&self) -> bool;

    /// Whether the body's first entry is a declaration, which a documentation
    /// comment moved after the `{` would come to document.
    fn starts_with_declaration(&self) -> bool;
}

impl Body for Block<'_> {
    fn is_empty(&self) -> bool {
        self.statements.is_empty()
    }

    fn starts_with_declaration(&self) -> bool {
        self.statements.first().is_some_and(Statement::is_local_type_declaration)
    }
}

impl Body for ClassBody<'_> {
    fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    fn starts_with_declaration(&self) -> bool {
        self.members.first().is_some_and(|member| {
            !matches!(member, ClassMember::Initializer(_) | ClassMember::Empty(_))
        })
    }
}

impl Body for InterfaceBody<'_> {
    fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    fn starts_with_declaration(&self) -> bool {
        self.members.first().is_some_and(|member| !matches!(member, InterfaceMember::Empty(_)))
    }
}

impl Body for EnumBody<'_> {
    fn is_empty(&self) -> bool {
        self.constants.is_empty() && !self.has_body_semicolon && self.members.is_empty()
    }

    fn starts_with_declaration(&self) -> bool {
        !self.constants.is_empty()
    }
}

impl Body for AnnotationInterfaceBody<'_> {
    fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    fn starts_with_declaration(&self) -> bool {
        self.members
            .first()
            .is_some_and(|member| !matches!(member, AnnotationInterfaceMember::Empty(_)))
    }
}

/// How many of the head-side `comments` before a `{` stay in front of it: those
/// before the first that would push the `{` to a later line, by being a line
/// comment or by starting a line.
pub fn comments_staying_before_brace(comments: &[Comment]) -> usize {
    comments
        .iter()
        .position(|comment| comment.is_line() || comment.preceded_by_newline())
        .unwrap_or(comments.len())
}

/// The head's side of [`format_head_body`]: the comments that stay before the
/// `{` at `body_start`, trailing the head, then the separator. None stays
/// after a line comment that moved behind the `{`.
fn write_brace_separator(
    body_start: u32,
    starts_with_declaration: bool,
    f: &mut JavaFormatter<'_, '_>,
) {
    let comments = f.comments();
    let moved_behind =
        comments.moved_line_comment_at(comments.position_after_character(body_start, b'{'));
    let comments = comments.comments_before(body_start);
    let staying = if moved_behind.is_some() { 0 } else { comments_staying_before_brace(comments) };
    let (staying, moving) = comments.split_at(staying);
    if starts_with_declaration && moving.iter().any(Comment::is_documentation) {
        write_head_body_separator(body_start, f);
    } else {
        FormatTrailingComments::Comments(staying).fmt(f);
        space().fmt(f);
    }
}

/// The separator between a head and its `{`-delimited `body`, then the body.
/// From the first comment before the `{` that is a line comment or starts a
/// line, comments move after the `{` for the body to print. Earlier ones stay:
///
/// ```java
/// if (full) /* by count */ { // or by weight
///
/// while (more) {
///   // drained in order
/// ```
///
/// None moves when a documentation comment would come to document the first
/// declaration. Then [`write_head_body_separator`] places them.
pub fn format_head_body<'a, T>(body: &AstNode<'_, 'a, T>, f: &mut JavaFormatter<'_, 'a>)
where
    T: Body,
    for<'p> AstNode<'p, 'a, T>: FormatWrite<'a>,
{
    write_brace_separator(body.span().start, body.starts_with_declaration(), f);
    body.write(f);
    body.format_trailing_comments(f);
}

/// The `{`-delimited frame every body sits in: `{}` when there is nothing to
/// write, otherwise braces around an indented body on lines of its own.
///
/// `span` ends with the body, its `{` is the first after `span`'s start, and
/// `is_empty` says the body has no entries. Comments before `span`'s end open
/// the frame, a line each, except a line comment kept on the `{`'s line.
///
/// The frame writes both line breaks, so `body` starts without one.
pub fn format_braced_body<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    is_empty: bool,
    span: Span,
    body: impl FnOnce(&mut JavaFormatter<'_, 'ast>),
) {
    "{".fmt(f);
    let kept = write_line_comment_after_brace(span.start, f);
    if !is_empty {
        write!(f, [block_indent(&format_once(body)), "}"]);
    } else if kept && f.comments().comments_before(span.end).is_empty() {
        write!(f, [hard_line_break(), "}"]);
    } else {
        write!(f, [format_dangling_comments(span).with_block_indent(), "}"]);
    }
}

/// Print the first comment after the first `{` from `start`, written there or
/// moved there by [`format_head_body`], on the `{`'s line where
/// `Comments::line_comment_stays_after_brace` keeps it. Returns whether it did.
fn write_line_comment_after_brace(start: u32, f: &mut JavaFormatter<'_, '_>) -> bool {
    let comments = f.comments();
    let first_entry = comments.token_start_after(comments.position_after_character(start, b'{'));
    let first = comments.comments_before(first_entry);
    if !first.first().is_some_and(|comment| comments.line_comment_stays_after_brace(comment)) {
        return false;
    }
    // Indented with the body, where a documentation comment's later lines go.
    indent(&FormatTrailingComments::Comments(&first[..1])).fmt(f);
    format_blank_line_after_bracket_comment(first[0], f);
    true
}

/// A [`format_braced_body`] attached to the header that ends at `header_end`,
/// after the comments between them.
pub fn format_attached_braced_body<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    header_end: u32,
    is_empty: bool,
    span: Span,
    body: impl FnOnce(&mut JavaFormatter<'_, 'ast>),
) {
    // Where the `{` starts, which may be written as a Unicode escape.
    let body_start = f.comments().token_start_after(header_end);
    write_brace_separator(body_start, false, f);
    format_braced_body(f, is_empty, Span::new(header_end, span.end), body);
}
