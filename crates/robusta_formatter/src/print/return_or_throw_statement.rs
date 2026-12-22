use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::print::semicolon::FormatContentWithSemicolon;
use crate::print::{FormatWrite, comments_move_name};
use crate::utils::assignment_like::{AssignmentLikeLayout, set_operands_layout};
use crate::utils::keyword_end;
use robusta_ast::{Expression, ReturnStatement, ThrowStatement};
use robusta_span::GetSpan;

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ReturnStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_keyword_expression_statement(f, "return", self, self.value().as_ref());
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ThrowStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_keyword_expression_statement(f, "throw", self, Some(&self.value()));
    }
}

/// Formats a `return`, `throw`, or `yield` statement.
pub fn format_keyword_expression_statement<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    keyword: &'static str,
    statement: &AstNode<'_, 'ast, impl GetSpan>,
    value: Option<&AstNode<'_, 'ast, Expression<'ast>>>,
) {
    let span = statement.span();
    let starts_next_line =
        value.is_some_and(|value| value_starts_next_line(span.start, value.span().start, f));
    let content = format_with(|f| {
        keyword.fmt(f);
        if let Some(value) = value {
            space().fmt(f);
            if starts_next_line {
                // The value starts its line, as after an assignment's operator.
                set_operands_layout(value, AssignmentLikeLayout::BreakAfterOperator, f);
                indent(value).fmt(f);
            } else {
                value.fmt(f);
            }
        }
    });
    let content_end =
        value.map_or_else(|| keyword_end(f, span.start, keyword), |value| value.span().end);
    let mut format = FormatContentWithSemicolon::new(&content, content_end, span.end);
    // The `;` of a switch rule's `throw` ends the rule (JLS 14.11.1).
    if matches!(statement.parent(), AstNodes::SwitchRule(_)) {
        format = format.moving_documentation_comments();
    }
    if let Some(value) = value {
        format = format.with_postfix_comments(value.inner(), f);
    }
    format.fmt(f);
}

/// Whether a comment after the keyword of the `return`, `throw`, or `yield`
/// at `statement_start` ends a line or starts one, which puts the value at
/// `value_start` on the next line. Printed comments count too.
pub fn value_starts_next_line(
    statement_start: u32,
    value_start: u32,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    comments_move_name(f.comments().all_comments_in_range(statement_start, value_start))
}
