use crate::ast_nodes::AstNode;
use crate::ast_nodes::impls::ast_nodes::format_node_trailing_comments;
use crate::formatter::prelude::*;
use crate::formatter::trivia::{format_leading_comments, format_trailing_comments};
use crate::print::FormatWrite;
use crate::print::semicolon::FormatContentWithSemicolon;
use crate::source_text;
use crate::utils::statement_body::{Body, format_braced_body};
use robusta_allocator::Vec;
use robusta_ast::{
    AnnotationInterfaceBody, AnnotationInterfaceMember, ClassBody, ClassMember, EnumBody,
    InterfaceBody, InterfaceMember,
};
use robusta_formatter_core::write;
use robusta_span::{GetSpan, Span};

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ClassBody<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_type_body(f, self.span, &self.members());
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, InterfaceBody<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_type_body(f, self.span, &self.members());
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, AnnotationInterfaceBody<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_type_body(f, self.span, &self.members());
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, EnumBody<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let body_semicolon = node.has_body_semicolon.then(|| {
            let constants_end = node.constants.last().map_or_else(
                || f.comments().position_after_character(node.span.start, b'{'),
                |constant| constant.span().end,
            );
            let end = f.comments().position_after_character(constants_end, b';');
            Span::new(end - 1, end)
        });
        let first_member = node.members.first().map_or(0, |member| member.span().start);
        format_braced_body(f, node.is_empty(), node.span, |f| {
            write_blank_line_at_body_start(node.span, f);
            let mut join = f.join_nodes_with_hardline();
            let constants = self.constants();
            for (index, constant) in constants.iter().enumerate() {
                let is_last = index + 1 == constants.len();
                let entry = format_with(|f| match body_semicolon {
                    // The constant's trailing comments follow the body's `;`.
                    Some(semicolon) if is_last => {
                        FormatContentWithSemicolon::new(
                            &constant,
                            constant.span().end,
                            semicolon.end,
                        )
                        .replacing_separator(trailing_comma_end(
                            constant.span().end,
                            semicolon.end,
                            f,
                        ))
                        .fmt(f);
                        format_node_trailing_comments(
                            node.span,
                            Span::new(constant.span().start, semicolon.end),
                            first_member,
                            true,
                            f,
                        );
                    }
                    _ if is_last => write!(f, [constant, if_group_breaks(&token(","))]),
                    _ => {
                        constant.fmt(f);
                        ",".fmt(f);
                    }
                });
                join.entry(constant.span(), &entry);
            }

            // The enum body's `;` has no node to carry its comments.
            if node.constants.is_empty()
                && let Some(semicolon) = body_semicolon
            {
                let entry = format_with(|f| {
                    format_leading_comments(semicolon).fmt(f);
                    ";".fmt(f);
                    format_trailing_comments(node.span, semicolon, first_member).fmt(f);
                });
                join.entry(semicolon, &entry);
            }

            join_type_members(&mut join, &self.members());
        });
    }
}

/// Where the trailing `,` after the constants ending at `constants_end` ends,
/// if the constants have one before the body's `;` ending at `semicolon_end`.
/// Only that `,` can come between them (JLS §8.9.1).
fn trailing_comma_end(
    constants_end: u32,
    semicolon_end: u32,
    f: &JavaFormatter<'_, '_>,
) -> Option<u32> {
    let next = f.comments().token_start_after(constants_end);
    // From the `;` itself, the range holds only the `;`.
    source_text::character_end(f.source_text().slice_range(next, semicolon_end), b',')
        .map(|end| next + u32::try_from(end).unwrap())
}

/// A type body member. Fields alone keep a source gap between them.
pub trait TypeMember: GetSpan + crate::ast_nodes::AstNodeListElement {
    fn is_field(&self) -> bool;
}

impl TypeMember for ClassMember<'_> {
    fn is_field(&self) -> bool {
        matches!(self, Self::Field(_))
    }
}

impl TypeMember for InterfaceMember<'_> {
    fn is_field(&self) -> bool {
        matches!(self, Self::Constant(_))
    }
}

impl TypeMember for AnnotationInterfaceMember<'_> {
    fn is_field(&self) -> bool {
        matches!(self, Self::Field(_))
    }
}

/// Format the braces at `span` around a type body's members.
fn format_type_body<'parent, 'a: 'parent, M: TypeMember + 'a>(
    f: &mut JavaFormatter<'_, 'a>,
    span: Span,
    members: &AstNode<'parent, 'a, Vec<'a, M>>,
) where
    AstNode<'parent, 'a, M>: Format<'a, JavaFormatContext<'a>>,
{
    format_braced_body(f, members.is_empty(), span, |f| {
        write_blank_line_at_body_start(span, f);
        join_type_members(&mut f.join_nodes_with_hardline(), members);
    });
}

/// Keep one blank line at the start of the type body at `span` where the
/// source has one after its `{`, or after the line comment kept on the `{`'s
/// line. Other bodies drop it.
fn write_blank_line_at_body_start(span: Span, f: &mut JavaFormatter<'_, '_>) {
    let brace_end = f.comments().position_after_character(span.start, b'{');
    let start = f
        .comments()
        .printed_line_comment_after(brace_end)
        .map_or(brace_end, |comment| comment.span.end);
    if f.source_text().lines_after_skipping_terminators(start, None) > 1 {
        empty_line().fmt(f);
    }
}

/// Separate members, preserving source gaps only between fields.
pub fn join_type_members<'parent, 'a: 'parent, M: TypeMember + 'a>(
    join: &mut JoinNodesBuilder<'_, '_, 'a, Line>,
    members: &AstNode<'parent, 'a, Vec<'a, M>>,
) where
    AstNode<'parent, 'a, M>: Format<'a, JavaFormatContext<'a>>,
{
    let mut previous_was_field = false;
    for member in members {
        let is_field = member.is_field();
        if previous_was_field && is_field {
            join.entry(member.span(), &member);
        } else {
            join.entry_with_empty_line(true, &member);
        }
        previous_was_field = is_field;
    }
}
