// Adapted from https://github.com/oxc-project/oxc/blob/732a8e42617296af7aed3b0b374cb76863ac0efc/crates/oxc_formatter/src/print/semicolon.rs

use crate::formatter::prelude::*;
use crate::formatter::trivia::{
    FormatTrailingComments, format_comment_slice_before_token, format_comment_slice_with_postfix,
    format_documentation_comments_before,
};
use crate::utils::expression::end_before_postfix_comment;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use robusta_ast::{Comment, Expression};
use robusta_span::Span;

/// The same-line comments after `content_end` that print behind the `;`
/// ending the node at `node_end`: `int x /* c */;` becomes `int x; /* c */`.
/// Only a run that ends the line moves; the trailing pass prints the other
/// comments before the `;` after it. Own-line comments stay before the `;`.
pub fn trailing_comments_to_move_behind_semicolon<'a>(
    f: &JavaFormatter<'_, 'a>,
    content_end: u32,
    node_end: u32,
) -> &'a [Comment] {
    let comments = f.comments();
    if !comments.has_comment_in_span(Span::new(content_end, node_end)) {
        return &[];
    }
    comments.end_of_line_comments_after(content_end)
}

/// Formats `content` followed by a `;`, printing the content's same-line
/// trailing comments behind the `;`: `int x /* c */;` becomes `int x; /* c */`.
/// A line comment among them does not break the group around the statement:
/// `while (a) x = 1 // c` + `;` prints `while (a) x = 1; // c`. Where a comment
/// trails the `;` on its line, the `;` keeps its line instead, as moving it
/// would join that comment to the line comment. A comment on a line of its own
/// before the `;` stays there too, and the `;` keeps its line.
///
/// Documentation comments stay before a `;` that could precede a declaration.
/// A trailing `///` can move when `else` or a `do`'s `while` follows instead.
pub struct FormatContentWithSemicolon<'b, T> {
    content: &'b T,
    /// End position of the content.
    content_end: u32,
    /// Start of the comments reserved for the semicolon printer.
    comment_start: u32,
    /// End position of the whole node, after the semicolon.
    node_end: u32,
    /// The end of a dropped separator that the `;` replaces.
    separator_end: Option<u32>,
    /// Whether documentation comments before the `;` stay before it.
    keeps_documentation_comments: bool,
    /// Whether a documentation comment after the `;` takes the comments on its
    /// line with it to lead what follows the node.
    documentation_comments_lead_next: bool,
    /// The line comment printed last in the content that rides past it behind
    /// the `;`.
    riding_comment: Option<Comment>,
}

impl<'b, T> FormatContentWithSemicolon<'b, T> {
    pub fn new(content: &'b T, content_end: u32, node_end: u32) -> Self {
        Self {
            content,
            content_end,
            comment_start: content_end,
            node_end,
            separator_end: None,
            keeps_documentation_comments: true,
            documentation_comments_lead_next: false,
            riding_comment: None,
        }
    }

    /// For a method or annotation interface element whose name's line comment
    /// rides past its empty `()` behind the `;`: the comments after the
    /// content on its line follow the `;` as if written after it, so a block
    /// comment starts the next line (`int a // c` + `() /* d */;` prints
    /// `int a(); // c` and `/* d */` below it).
    pub fn with_riding_comment(mut self, comment: Option<Comment>) -> Self {
        self.riding_comment = comment;
        self
    }

    /// For a `;` no declaration can follow, as one ending a module directive
    /// (JLS §7.7) or a switch rule (JLS §14.11.1): documentation comments move
    /// behind it as well.
    pub fn moving_documentation_comments(mut self) -> Self {
        self.keeps_documentation_comments = false;
        self
    }

    /// For an import, which sorting moves without a documentation comment on
    /// the line after its `;`: the comments on that line lead what follows.
    pub fn leading_next_with_documentation_comments(mut self) -> Self {
        self.documentation_comments_lead_next = true;
        self
    }

    /// For a `;` that replaces a dropped separator ending at `end`, as the one
    /// ending enum constants replaces their trailing `,`: the comments after
    /// that separator on its line follow the `;`, so a line comment moved
    /// behind the `;` rides that line.
    pub fn replacing_separator(mut self, end: Option<u32>) -> Self {
        self.separator_end = end;
        self
    }

    /// The comments after `content_end` that print behind the `;`. A dropped
    /// separator that starts a later line moves in front of the comments on
    /// its line before it drops, so they join the run: `B` + `, // c` + `;`
    /// prints `B; // c`, as `B, // c` + `;` does. After a line comment ending
    /// the content's line, they follow the `;` instead.
    fn comments_to_move<'a>(&self, content_end: u32, f: &JavaFormatter<'_, 'a>) -> &'a [Comment] {
        let comments = trailing_comments_to_move_behind_semicolon(f, content_end, self.node_end);
        let Some(separator_end) = self.separator_end else {
            return comments;
        };
        if comments.last().is_some_and(Comment::is_line) {
            return comments;
        }
        let pending = f.comments().comments_after(content_end);
        let line = f.comments().end_of_line_comments_after(separator_end);
        if line.is_empty() || line.first() != pending.get(comments.len()) {
            return comments;
        }
        &pending[..comments.len() + line.len()]
    }

    /// Takes the comments moved behind a final postfix operator that would
    /// otherwise escape the statement. Documentation stays before the `;`
    /// when a declaration can follow. A trailing `k // c` + `++;` prints
    /// `k++; // c`.
    pub fn with_postfix_comments(
        mut self,
        expression: &Expression<'_>,
        f: &JavaFormatter<'_, '_>,
    ) -> Self {
        self.comment_start = end_before_postfix_comment(
            expression,
            Span::new(self.content_end, self.node_end),
            self.keeps_documentation_comments,
            f,
        );
        self
    }
}

impl<'a, T> Format<'a, JavaFormatContext<'a>> for FormatContentWithSemicolon<'_, T>
where
    T: Format<'a, JavaFormatContext<'a>>,
{
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let content_end = self.comment_start;
        format_content_without_comments_after(self.content, content_end, f);
        // A comment on a line of its own before the `;` stays there with the
        // comments before it, and the `;` keeps its line: the next one after a
        // line comment, or after a block comment that ends its line.
        let before = f.comments().comments_before(self.node_end);
        let moved_block = before.first().filter(|comment| {
            comment.span.start < self.content_end
                && comment.is_block()
                && comment.preceded_by_newline()
        });
        // After a line comment on the last enum constant, a second line
        // comment loses its leading `,` and becomes an own-line comment.
        let drops_comma_before_line_comment = self.separator_end.is_some()
            && before.iter().filter(|comment| comment.is_line()).nth(1).is_some();
        let keeps_semicolon_line = before.iter().any(|comment| {
            comment.preceded_by_newline()
                && (moved_block.is_none() || comment.span.start >= self.content_end)
        });
        let after = f.comments().comments_trailing_on_line_after(self.node_end);
        let comment_follows = !after.is_empty()
            && (!self.documentation_comments_lead_next
                || !after.iter().any(Comment::is_documentation));
        if drops_comma_before_line_comment
            || keeps_semicolon_line
            || (moved_block.is_some()
                && ((self.keeps_documentation_comments
                    && before.iter().any(Comment::is_documentation))
                    || (comment_follows && before.last().is_some_and(Comment::is_line))))
        {
            let postfix_end = moved_block.and_then(|_| {
                let has_documentation_before_postfix = before
                    .iter()
                    .take_while(|comment| comment.span.start < self.content_end)
                    .any(Comment::is_documentation);
                (!has_documentation_before_postfix).then_some(self.content_end)
            });
            format_comment_slice_with_postfix(before, postfix_end, f);
            if let Some(last) = before.last().filter(|comment| comment.is_block())
                && f.source_text().contains_newline_between(last.span.end, self.node_end)
            {
                hard_line_break().fmt(f);
            }
            ";".fmt(f);
            return;
        }
        if let Some(comment) = moved_block {
            // The trailing pass prints the moved run outside the statement's group.
            ";".fmt(f);
            f.context_mut().comments_mut().mark_comment_pending_behind(
                self.node_end,
                self.content_end,
                comment,
            );
            return;
        }
        let before_continuation = f.context().continuation_body_end == Some(self.node_end);
        let mut comments = self.comments_to_move(content_end, f);
        // Keep own-line documentation and runs with multiline blocks in place.
        let moves_markdown = before_continuation
            && comments
                .last()
                .is_some_and(|comment| comment.is_line() && comment.is_documentation())
            && !comments.iter().any(Comment::is_multiline_block)
            && f.comments().documentation_comment_run(content_end, self.node_end).len()
                <= comments.len();
        if self.keeps_documentation_comments && !moves_markdown {
            let after_documentation =
                format_documentation_comments_before(content_end, self.node_end, f);
            if after_documentation != content_end {
                comments = self.comments_to_move(after_documentation, f);
            }
        }
        // The riding comment ends the line unless a documentation comment kept
        // before the `;` printed after it. The trailing pass prints the
        // comments after the content as those after the `;`.
        if let Some(riding) = self.riding_comment
            && f.comments().printed_comments().last() == Some(&riding)
        {
            ";".fmt(f);
            let span = Span::new(content_end, self.node_end);
            let line_end =
                if f.comments().has_comment_in_span(span) { span.start } else { span.end };
            f.context_mut().comments_mut().mark_line_comment_moved_behind(
                self.node_end,
                line_end,
                &riding,
            );
            return;
        }
        if comments.last().is_some_and(Comment::is_line) && comment_follows {
            // In front of the line comment, the `;` would bring the comment
            // after it onto that line.
            format_comment_slice_before_token(comments, f);
            ";".fmt(f);
            return;
        }
        ";".fmt(f);
        // A comment spanning lines would expand the group around an unbraced
        // body that this `;` ends: what prints after the body, the trailing
        // pass or the `else` or `while` that continues the statement, prints
        // the run after the `;`, outside the group.
        if f.context().unbraced_body_end != Some(self.node_end)
            || !comments.iter().any(Comment::is_multiline_block)
        {
            FormatTrailingComments::Dangling(comments).fmt(f);
        }
        if let Some(comment) = comments.last().filter(|comment| comment.is_line()) {
            // After a moved postfix operator, comments still before the `;` start the next line.
            let line_end = f
                .comments()
                .comments_before(self.node_end)
                .first()
                .filter(|pending| pending.span.start >= comment.span.end)
                .map_or(self.separator_end.unwrap_or(self.node_end), |pending| pending.span.start);
            f.context_mut().comments_mut().mark_line_comment_moved_behind(
                self.node_end,
                line_end,
                comment,
            );
        }
    }
}
