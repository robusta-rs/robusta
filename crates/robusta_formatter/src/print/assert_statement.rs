use robusta_ast::{AssertStatement, Expression};
use robusta_span::GetSpan;

use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::formatter::trivia::format_hoisted_leading_comments;
use crate::print::semicolon::FormatContentWithSemicolon;
use crate::print::text_block::breaks_before_text_block;
use crate::print::{FormatWrite, format_indented_continuation};
use crate::utils::conditional::format_trailing_comments;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, AssertStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let content = format_with(|f| {
            "assert".fmt(f);
            space().fmt(f);
            let condition_end = node.condition.span().end;
            if let Some(message) = self.message() {
                format_content_without_comments_after(&self.condition(), condition_end, f);
                format_message(&message, condition_end, f);
            } else {
                self.condition().fmt(f);
            }
        });
        let last = node.message.as_ref().unwrap_or(&node.condition);
        FormatContentWithSemicolon::new(&content, last.span().end, node.span.end)
            .with_postfix_comments(last, f)
            .fmt(f);
    }
}

/// Format the `:` and the message after the condition ending at `condition_end`,
/// with the comments between them placed as around a conditional's `:`.
fn format_message<'a>(
    message: &AstNode<'_, 'a, Expression<'a>>,
    condition_end: u32,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let span = message.span();
    format_trailing_comments(condition_end, span.start, b':', f);
    let comments = f.comments();
    let breaks = comments.moved_line_comment_at(condition_end).is_some()
        || comments.printed_line_comment_after(condition_end).is_some()
        || comments.has_leading_own_line_comment(span.start)
        || breaks_before_text_block(message.inner(), f);
    let separator = if breaks { hard_line_break() } else { soft_line_break_or_space() };
    let detail = format_once(|f| {
        format_hoisted_leading_comments(span).fmt(f);
        ":".fmt(f);
        space().fmt(f);
        message.fmt(f);
    });
    format_indented_continuation(separator, &detail, f);
}
