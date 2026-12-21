// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/crates/oxc_formatter/src/print/variable_declaration.rs

use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::print::annotations::{
    annotations_measure_name, format_modifiers_grouped, format_pattern_modifiers, type_starts_line,
};
use crate::print::array_dimension::type_wraps_line;
use crate::print::semicolon::FormatContentWithSemicolon;
use crate::print::{FormatWrite, NameBreak, format_type_before_name, short_type_keeps_name};
use crate::utils::assignment_like::AssignmentLike;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::statement_body::format_on_wrapped_line;
use robusta_allocator::Vec;
use robusta_ast::{FieldDeclaration, LocalVariableDeclaration, VariableDeclarator};
use robusta_formatter_core::{format_args, write};
use robusta_span::GetSpan;

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, FieldDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        format_modifiers_grouped(f, &self.modifiers());
        let wrapped = type_wraps_line(f, &node.ty);
        let declarators = &self.declarators();
        format_type_and_declarators(f, &self.ty(), wrapped, declarators, Some(node.span.end));
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, LocalVariableDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let wrapped = node.ty.as_type().is_some_and(|ty| type_wraps_line(f, ty));
        if let Some(keyword) = keyword_before(self) {
            // The pattern is inside other code, which prints what follows it.
            let rest = format_with(|f| {
                format_type_and_declarators(f, &self.ty(), wrapped, &self.declarators(), None);
            });
            let double = keyword == PatternKeyword::Case;
            format_pattern_modifiers(f, &self.modifiers(), double, &rest);
            return;
        }
        format_modifiers_grouped(f, &self.modifiers());
        // A basic `for` initializer, a resource, and a type pattern use the same
        // production inside other code, which prints any `;` that follows.
        let node_end = (!matches!(
            self.parent(),
            AstNodes::ForStatement(_) | AstNodes::TryStatement(_) | AstNodes::TypePattern(_)
        ))
        .then_some(node.span.end);
        format_type_and_declarators(f, &self.ty(), wrapped, &self.declarators(), node_end);
    }
}

/// Format the type and `VariableDeclaratorList` fields and locals share
/// (JLS §8.3, §14.4), then the `;` ending the declaration at `node_end`, when
/// the declaration prints one. The declarators continue a line `wrapped` by a
/// comment before a type argument list or array dimension.
fn format_type_and_declarators<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    ty: &(impl Format<'a, JavaFormatContext<'a>> + GetSpan),
    wrapped: bool,
    declarators: &AstNode<'_, 'a, Vec<'a, VariableDeclarator<'a>>>,
    node_end: Option<u32>,
) {
    let type_end = ty.span().end;
    let content_end = declarators.last().map_or(type_end, |last| last.span.end);
    let content = format_with(|f| {
        let ty = format_with(|f| {
            let ty = format_with(|f| format_content_without_comments_after(ty, type_end, f));
            format_type_before_name(&ty, name_break(declarators, f), f);
        });
        let declarators = format_with(|f| format_on_wrapped_line(wrapped, declarators, f));
        write!(f, [group(&format_args!(ty, declarators))]);
    });
    let Some(node_end) = node_end else {
        content.fmt(f);
        return;
    };
    let mut format = FormatContentWithSemicolon::new(&content, content_end, node_end);
    if let Some(init) = declarators.last().and_then(|last| last.init.as_ref())
        && let Some(init) = init.as_expression()
    {
        format = format.with_postfix_comments(init, f);
    }
    format.fmt(f);
}

impl<'a> Format<'a, JavaFormatContext<'a>> for AstNode<'_, 'a, Vec<'a, VariableDeclarator<'a>>> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let length = self.len();

        let is_parent_for_loop = matches!(self.parent().parent(), AstNodes::ForStatement(_));

        let has_any_initializer = self.iter().any(|declarator| declarator.init.is_some());

        let format_separator = format_with(|f| {
            if !is_parent_for_loop && has_any_initializer {
                write!(f, hard_line_break());
            } else {
                write!(f, soft_line_break_or_space());
            }
        });

        let mut declarators = self.iter();
        let Some(first_declarator) = declarators.next() else {
            return;
        };

        let name_start = first_declarator.span.start;
        let name_break = name_break(self, f);
        if length == 1 {
            super::format_name_after_type(name_start, &first_declarator, name_break, f);
            return;
        }

        // Later declarators line up below a moved first one.
        let all = format_once(|f| {
            first_declarator.fmt(f);
            for declarator in declarators {
                write!(f, [",", format_separator, declarator]);
            }
        });
        // The list's break measures the line only up to the next break.
        let name_break = match name_break {
            NameBreak::IfNotFitsFlat => NameBreak::IfNotFits,
            name_break => name_break,
        };
        super::format_separated_name(name_start, &all, name_break, false, f);
    }
}

/// Where the name of the first declarator moves below the type of a field or
/// a local variable: never after a type that [keeps the
/// name](short_type_keeps_name) where it starts its line, and measured flat
/// after [grouped annotations](annotations_measure_name).
fn name_break(
    declarators: &AstNode<'_, '_, Vec<'_, VariableDeclarator<'_>>>,
    f: &JavaFormatter<'_, '_>,
) -> NameBreak {
    let (ty, starts_line, grouped) = match declarators.parent() {
        AstNodes::FieldDeclaration(field) => (
            Some(&field.ty),
            type_starts_line(&field.modifiers),
            annotations_measure_name(&field.modifiers, false),
        ),
        AstNodes::LocalVariableDeclaration(local) if keyword_before(local).is_some() => {
            (local.ty.as_type(), false, annotations_measure_name(&local.modifiers, false))
        }
        AstNodes::LocalVariableDeclaration(local) => (
            local.ty.as_type(),
            type_starts_line(&local.modifiers),
            annotations_measure_name(&local.modifiers, false),
        ),
        _ => return NameBreak::IfNotFits,
    };
    let keeps = starts_line
        && ty
            .zip(declarators.first())
            .is_some_and(|(ty, first)| short_type_keeps_name(ty, first.span.start, false, f));
    NameBreak::new(keeps, grouped)
}

/// The keyword a type pattern directly follows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PatternKeyword {
    Instanceof,
    Case,
}

/// The keyword `local` directly follows where it is a type pattern after
/// `instanceof` or `case`, rather than a record pattern's component. Its
/// first annotation stays on the keyword's line, since the line does not
/// break after the keyword.
fn keyword_before(local: &AstNode<'_, '_, LocalVariableDeclaration<'_>>) -> Option<PatternKeyword> {
    let AstNodes::TypePattern(pattern) = local.parent() else {
        return None;
    };
    match pattern.parent() {
        AstNodes::RecordPattern(_) => None,
        AstNodes::CasePatternLabel(_) => Some(PatternKeyword::Case),
        _ => Some(PatternKeyword::Instanceof),
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, VariableDeclarator<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        AssignmentLike::VariableDeclarator(self).fmt(f);
    }
}
