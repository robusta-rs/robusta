use crate::ast_nodes::AstNode;
use crate::formatter::builders::wrapped_indent;
use crate::formatter::prelude::*;
use crate::formatter::separated::{
    format_after_opening_paren_comment, format_delimited_frame, format_opening_bracket,
};
use crate::formatter::trivia::{FormatTrailingComments, format_leading_comments};
use crate::print::annotations::format_modifiers_inline;
use crate::print::{FormatWrite, format_separated_name};
use crate::utils::braced_body::format_head_body;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::statement_body::{
    format_continuation_keyword, write_keyword_after_block, write_node_with_terminator,
};
use robusta_ast::{CatchClause, CatchParameter, Resource, TryStatement};
use robusta_formatter_core::write;
use robusta_span::{GetSpan, Span};

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, TryStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        "try".fmt(f);
        if !node.resources.is_empty() {
            space().fmt(f);
            format_resource_specification(f, &self.resources(), node.resources_trailing_semicolon);
        }
        let block = format_once(|f| format_head_body(&self.block(), f));
        if !node.catches.is_empty() || node.finally_block.is_some() {
            format_content_without_comments_after(&block, node.block.span.end, f);
        } else {
            block.fmt(f);
        }
        for (index, catch) in self.catches().iter().enumerate() {
            if index + 1 < node.catches.len() || node.finally_block.is_some() {
                format_content_without_comments_after(&catch, catch.span.end, f);
            } else {
                catch.fmt(f);
            }
        }
        if let Some(finally_block) = self.finally_block() {
            let previous_end =
                node.catches.last().map_or(node.block.span.end, |catch| catch.span.end);
            format_continuation_keyword(f, "finally", previous_end);
            format_head_body(&finally_block, f);
        }
    }
}

fn format_resource_specification<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    resources: &AstNode<'_, 'ast, robusta_allocator::Vec<'ast, Resource<'ast>>>,
    trailing_semicolon: bool,
) {
    let last_end = resources.last().expect("a resource specification has a resource").span().end;
    let count = resources.len();
    let first_start = resources.first().expect("a resource").span().start;
    format_delimited_frame(f, format_opening_bracket("(", first_start), ")", None, |f| {
        for (index, resource) in resources.iter().enumerate() {
            if index > 0 {
                soft_line_break_or_space().fmt(f);
            }
            format_resource_entry(f, &resource, index + 1 < count || trailing_semicolon);
        }
        let comments = f.comments().comments_before_character(last_end, b')');
        FormatTrailingComments::Comments(comments).fmt(f);
    });
}

/// A resource and its `;`, whose line's comments trail it.
fn format_resource_entry<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    resource: &AstNode<'_, 'ast, Resource<'ast>>,
    semicolon: bool,
) {
    if semicolon {
        write_node_with_terminator(resource, ";", f);
        let end = f.comments().position_after_character(resource.span().end, b';');
        let comments = f.comments().end_of_line_comments_after(end);
        FormatTrailingComments::Comments(comments).fmt(f);
    } else {
        format_content_without_comments_after(resource, resource.span().end, f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, CatchClause<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let comments = f.comments().comments_before(self.span.start);
        write_keyword_after_block(comments, "catch", f);
        write!(f, [space(), self.param()]);
        format_head_body(&self.block(), f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, CatchParameter<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let span = self.span;
        "(".fmt(f);
        let comments = f.comments();
        // The leading comments, those between `catch` and `(` included, start
        // a line where the source does: before the first, and after each, even
        // where the `(` comes between.
        let leading = comments.comments_before(span.start);
        let leading_comment_with_break = leading.iter().enumerate().any(|(index, comment)| {
            let next = leading.get(index + 1).map_or(span.start, |next| next.span.start);
            comment.preceded_by_newline()
                || f.source_text().contains_newline_between(comment.span.end, next)
        });
        let trailing_comment_with_break = comments
            .comments_before_character(span.end, b')')
            .iter()
            .any(|comment| comment.is_line() || comment.preceded_by_newline());
        // The comments before the `)` trail the name, inside the parentheses.
        let trailing = format_once(|f| {
            let comments = f.comments().comments_before_character(span.end, b')');
            FormatTrailingComments::Comments(comments).fmt(f);
        });
        let parameter = format_once(|f| {
            format_leading_comments(Span::empty(span.start)).fmt(f);
            format_catch_parameter(f, self);
            trailing.fmt(f);
        });
        if !format_after_opening_paren_comment(f, span.start, &parameter) {
            if leading_comment_with_break || trailing_comment_with_break {
                soft_block_indent(&parameter).fmt(f);
            } else {
                format_catch_parameter(f, self);
                trailing.fmt(f);
            }
        }
        ")".fmt(f);
    }
}

/// The parameter wraps inside the `catch` parentheses, as dart format wraps an
/// `if`.
fn format_catch_parameter<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    param: &AstNode<'_, 'ast, CatchParameter<'ast>>,
) {
    let content = format_once(|f| {
        let ty = format_once(|f| {
            format_modifiers_inline(f, &param.modifiers());
            // The comments before the name lead the name.
            let ty = param.ty();
            format_content_without_comments_after(&ty, ty.span().end, f);
        });
        wrapped_indent(true, &ty).fmt(f);
        let name = format_once(|f| {
            format_content_without_comments_after(&param.name(), param.name.span.end, f);
        });
        format_separated_name(param.name.span.start, true, &name, f);
    });
    group(&content).fmt(f);
}
