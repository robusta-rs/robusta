// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/crates/oxc_formatter/src/print/as_or_satisfies_expression.rs
// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_formatter/src/print/mod.rs

use robusta_ast::{CastExpression, Comment};
use robusta_formatter_core::{FormatElements, GroupMode, format_args};
use robusta_span::GetSpan;

use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::formatter::separated::format_after_opening_paren_comment;
use crate::formatter::trivia::{FormatTrailingComments, format_hoisted_leading_comments};
use crate::print::intersection_type::format_type_bounds;
use crate::print::text_block::breaks_before_text_block;
use crate::print::{
    FormatWrite, OperandLayout, comments_after_prefix_operator, format_wrapped_continuation,
};
use crate::utils::assignment_like::left_trailing_comments;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::is_header_condition;
use crate::utils::member_chain::{write_closing_brackets_group, write_moved_in_cast_operand};

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, CastExpression<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let types_end = self.additional_bounds.last().map_or(self.ty.span(), GetSpan::span).end;
        let format_types = format_once(|f| {
            format_content_without_comments_after(
                &format_once(|f| {
                    format_hoisted_leading_comments(self.ty.span()).fmt(f);
                    format_type_bounds(
                        f,
                        std::iter::once(self.ty()).chain(self.additional_bounds().iter()),
                    );
                }),
                types_end,
                f,
            );
            FormatTrailingComments::Comments(left_trailing_comments(types_end, b')', f)).fmt(f);
        });
        let groups = f.context_mut().take_cast_groups(self.span);
        "(".fmt(f);
        // Only a comment breaks the line inside the parentheses. The types
        // break only when they do not fit before the break after the `)`,
        // and an enclosing cast breaks after its `)` first.
        if format_after_opening_paren_comment(f, self.ty.span().start, &format_types).is_none()
            && let Some(types) = f.intern(&format_types)
        {
            let will_break = types.will_break();
            let types = format_with(|f| f.write_element(types.clone()));
            if will_break {
                block_indent(&types).fmt(f);
            } else if let Some(groups) = groups {
                groups.write_types(&types, f);
            } else {
                group(&types).last_resort().fmt(f);
            }
        }
        let has_deferred_comment =
            !f.comments().comments_before_character(types_end, b')').is_empty();
        let (glued, layout) =
            comments_after_prefix_operator(self.operand.span().start, has_deferred_comment, f);
        ")".fmt(f);
        FormatTrailingComments::Comments(glued).fmt(f);
        let in_header = is_header_condition(self.parent(), self.span);
        // A text block's line breaks also break the line after the `)`, unless a multi-line
        // block comment ends that line, which would lead the operand on the next pass.
        let breaks_before_operand = breaks_before_text_block(&self.operand, f)
            && !glued.last().is_some_and(Comment::is_multiline_block);
        // The closing brackets that end the operand start their line only
        // where the operand breaks, not where the line breaks after the `)`.
        let brackets = f.context_mut().take_closing_brackets_group(self.span);
        let moved_in = f.context_mut().take_moved_in_operand(self.span);
        let node = self.operand();
        let operand = format_with(|f| write_closing_brackets_group(&node, brackets, f));
        match layout {
            // The line breaks after the `)` only when it does not fit up to the operand's first
            // break once the breaks around the cast are taken.
            OperandLayout::Inline if !breaks_before_operand => {
                let line = soft_line_break_or_space();
                if let Some(groups) = groups {
                    let id = groups.write_line(&wrapped_indent(in_header, &line), f);
                    let operand = format_with(|f| match moved_in {
                        Some(moved_in) => write_moved_in_cast_operand(&node, &operand, moved_in, f),
                        None => operand.fmt(f),
                    });
                    indent_if_group_breaks(&operand, id).fmt(f);
                } else {
                    format_wrapped_continuation(
                        line,
                        &operand,
                        GroupMode::MeasureFlat,
                        in_header,
                        f,
                    );
                }
            }
            OperandLayout::Inline | OperandLayout::SoftBreak => {
                let line = soft_line_break_or_space();
                group(&wrapped_indent(in_header, &format_args!(line, operand))).fmt(f);
            }
            OperandLayout::HardBreak => {
                wrapped_indent(in_header, &format_args!(hard_line_break(), operand)).fmt(f);
            }
        }
    }
}
