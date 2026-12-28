use crate::ast_nodes::AstNode;
use crate::ast_nodes::impls::ast_nodes::format_node_leading_comments;
use crate::formatter::prelude::*;
use crate::formatter::trivia::comments_before_break;
use crate::print::annotations::{
    annotations_measure_name, annotations_stack, format_method_modifiers, type_starts_line,
};
use crate::print::array_dimension::{format_array_type_dimensions_with_indent, type_wraps_line};
use crate::print::class::{FormatDeclarationClause, format_declaration_header};
use crate::print::parameters::{format_empty_parameters, format_parameter_list};
use crate::print::semicolon::FormatContentWithSemicolon;
use crate::print::{
    FormatWrite, NameBreak, comments_move_name, format_name_after_type_with_indent,
    format_type_before_name, format_wrapped_continuation, short_type_keeps_name,
    short_width_keeps_name,
};
use crate::utils::braced_body::format_head_body;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::statement_body::{format_callee, format_on_wrapped_line_with_indent};
use robusta_allocator::Vec;
use robusta_ast::{
    AnnotationInterfaceElementDeclaration, ArrayTypeDimension, Block, Comment,
    CompactConstructorDeclaration, ConstructorDeclaration, FormalParameters, MethodDeclaration,
    MethodResult, Modifier, Type, TypeParameters,
};
use robusta_formatter_core::{FormatElements, GroupMode, format_args, write};
use robusta_span::{GetSpan, Span};
use std::cell::Cell;

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, MethodDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let method = self.inner();
        let signature = Signature {
            modifiers: self.modifiers(),
            type_params: self.type_params(),
            return_type: Some(self.return_type()),
            name: self.name(),
            parameters: self.params(),
            dimensions: Some(self.post_paren_dimensions()),
            throws: self.throws(),
            body: self.body(),
            end: method.span.end,
        };
        let header_end = format_signature(f, &signature);
        if let Some(body) = &signature.body {
            format_head_body(body, f);
        } else {
            // The header, already printed, is the content before the `;`.
            FormatContentWithSemicolon::new(&(), header_end, method.span.end).fmt(f);
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ConstructorDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let signature = Signature {
            modifiers: self.modifiers(),
            type_params: self.type_params(),
            return_type: None,
            name: self.name(),
            parameters: self.params(),
            dimensions: None,
            throws: self.throws(),
            body: Some(self.body()),
            end: self.span.end,
        };
        format_signature(f, &signature);
        if let Some(body) = &signature.body {
            let riding = signature.type_parameters_comment_past_empty_list(f);
            if let Some(comment) = riding {
                let brace_end = f.comments().position_after_character(body.span.start, b'{');
                f.context_mut()
                    .comments_mut()
                    .mark_line_comment_moved_behind(brace_end, brace_end, &comment);
            }
            format_head_body(body, f);
            if body.statements.is_empty()
                && let Some(comment) = riding
            {
                let end = self.span.end;
                f.context_mut().comments_mut().mark_line_comment_moved_behind(end, end, &comment);
            }
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, CompactConstructorDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        format_method_modifiers(f, &self.modifiers());
        format_content_without_comments_after(&self.name(), node.name.span.end, f);
        format_head_body(&self.body(), f);
    }
}

/// A method or constructor header through its `throws` clause.
struct Signature<'parent, 'a, Name> {
    modifiers: AstNode<'parent, 'a, Vec<'a, Modifier<'a>>>,
    type_params: Option<AstNode<'parent, 'a, TypeParameters<'a>>>,
    /// `None` for a constructor.
    return_type: Option<AstNode<'parent, 'a, MethodResult<'a>>>,
    name: AstNode<'parent, 'a, Name>,
    parameters: AstNode<'parent, 'a, FormalParameters<'a>>,
    /// A method's obsolete dimensions after the parameter list (`int f()[]`).
    dimensions: Option<AstNode<'parent, 'a, Vec<'a, ArrayTypeDimension<'a>>>>,
    throws: AstNode<'parent, 'a, Vec<'a, Type<'a>>>,
    /// `None` for a bodyless method.
    body: Option<AstNode<'parent, 'a, Block<'a>>>,
    /// The end of the declaration.
    end: u32,
}

impl<Name: GetSpan> Signature<'_, '_, Name> {
    /// A comment printed after a constructor's type parameters rides past the
    /// empty list when it has no clause or other header comment to stop it.
    fn type_parameters_comment_past_empty_list(
        &self,
        f: &JavaFormatter<'_, '_>,
    ) -> Option<Comment> {
        let type_params = self.type_params.as_ref()?;
        if self.parameters.receiver.is_some()
            || !self.parameters.items.is_empty()
            || !self.throws.is_empty()
            || self.name_moves(f)
        {
            return None;
        }
        f.comments().printed_line_comment_after(type_params.span.end).filter(|comment| {
            comment.span.end <= self.name.span().start
                && !comment.preceded_by_newline()
                && !comment.is_documentation()
        })
    }

    /// The line comment that would join a line comment before the name.
    fn following_line_comment(
        &self,
        comment: &Comment,
        f: &JavaFormatter<'_, '_>,
    ) -> Option<Comment> {
        let comments = f.comments();
        let brace_end = self
            .body
            .filter(|body| !body.statements.is_empty())
            .map(|body| comments.position_after_character(body.span.start, b'{'));
        let line_end = brace_end.unwrap_or(self.end);
        let before_empty_constructor = self.return_type.is_none()
            && self.parameters.receiver.is_none()
            && self.parameters.items.is_empty()
            && self.throws.is_empty()
            && self.body.is_some_and(|body| body.statements.is_empty());
        comments
            .line_comment_after_on_line(comment, brace_end, self.end)
            .filter(|next| {
                // Only the first comment inside the list can stay on the `(` line.
                let parameters = self.parameters.span;
                if parameters.contains_inclusive(next.span)
                    && comments.has_any_comment_in_range(parameters.start, next.span.start)
                {
                    return false;
                }
                !(before_empty_constructor
                    && next.is_documentation()
                    && next.span.start >= line_end)
            })
            .copied()
    }

    /// Whether a constructor's name moves to the line after its type
    /// parameters, as after a return type: where a comment before it would
    /// move a name after a type, other than a `//` comment ending their line,
    /// which rides past the name. In front of such a line comment, the name
    /// also moves where it would bring another comment onto that line: one
    /// between them, the block comment after it, which stays before the `(`,
    /// or a `//` comment later on the header's line.
    fn name_moves(&self, f: &JavaFormatter<'_, '_>) -> bool {
        let Some(type_params) = &self.type_params else {
            return false;
        };
        let comments = f.comments();
        let name = self.name.span();
        let before_name = || comments.all_comments_in_range(type_params.span.end, name.start);
        let rides = |comment: &Comment| {
            comment.is_line() && !comment.is_documentation() && !comment.preceded_by_newline()
        };
        if comments_move_name(before_name().filter(|comment| !rides(comment))) {
            return true;
        }
        let mut riding = before_name().skip_while(|comment| !rides(comment));
        riding.next().is_some_and(|comment| {
            riding.next().is_some()
                || comments
                    .all_comments_in_range(name.end, self.parameters.span.start)
                    .next()
                    .is_some_and(|comment| comment.is_block() && !comment.preceded_by_newline())
                || self.following_line_comment(comment, f).is_some()
        })
    }

    /// Whether `result` [keeps the name](short_width_keeps_name) where it
    /// starts its line: after annotations alone, or after type parameters,
    /// whose line breaks before it where the name does not fit there too.
    fn result_keeps_name(&self, result: &MethodResult<'_>, f: &JavaFormatter<'_, '_>) -> bool {
        let name_start = self.name.span().start;
        (self.type_params.is_some() || type_starts_line(&self.modifiers))
            && match result {
                MethodResult::Void(void) => {
                    short_width_keeps_name("void".len(), void.span.start, name_start, true, f)
                }
                _ => result
                    .as_type()
                    .is_some_and(|ty| short_type_keeps_name(ty, name_start, true, f)),
            }
    }
}

/// Returns the end of the header, where the body or `;` follows.
fn format_signature<'parent, 'a, Name: GetSpan>(
    f: &mut JavaFormatter<'_, 'a>,
    signature: &Signature<'parent, 'a, Name>,
) -> u32
where
    AstNode<'parent, 'a, Name>: Format<'a, JavaFormatContext<'a>>,
{
    format_method_modifiers(f, &signature.modifiers);
    format_signature_after_modifiers(f, signature)
}

/// [`format_signature`] from the type parameters, the return type or the name.
fn format_signature_after_modifiers<'parent, 'a, Name: GetSpan>(
    f: &mut JavaFormatter<'_, 'a>,
    signature: &Signature<'parent, 'a, Name>,
) -> u32
where
    AstNode<'parent, 'a, Name>: Format<'a, JavaFormatContext<'a>>,
{
    // Grouped annotations measure the type parameters flat, so they take a
    // line of their own where the type parameters break.
    let stacked = annotations_stack(&signature.modifiers);
    let annotations_grouped = annotations_measure_name(&signature.modifiers, stacked);
    let Some(return_type) = signature.return_type else {
        let Some(type_params) = &signature.type_params else {
            return format_name_through_throws(f, signature, None);
        };
        if !signature.name_moves(f) {
            if annotations_grouped {
                group(type_params).measure_flat().fmt(f);
            } else {
                type_params.fmt(f);
            }
            space().fmt(f);
            return format_name_through_throws(f, signature, None);
        }
        // The name moves to the next line, as after a return type.
        let name_start = signature.name.span().start;
        format_content_without_comments_after(type_params, type_params.span.end, f);
        let mut header_end = 0;
        let rest = format_once(|f| header_end = format_name_through_throws(f, signature, None));
        format_name_after_type_with_indent(name_start, &rest, NameBreak::IfNotFits, true, f);
        return header_end;
    };
    let type_params_id = signature.type_params.as_ref().map(|type_params| {
        let id = f.state().group_id("type_parameters");
        let content = format_once(|f| {
            format_content_without_comments_after(type_params, type_params.span.end, f);
        });
        let type_params = group(&content).with_group_id(Some(id));
        if annotations_grouped {
            write!(f, [group(&type_params).measure_flat()]);
        } else {
            write!(f, [type_params]);
        }
        id
    });
    let comments = f.comments();
    let line_end = signature
        .type_params
        .as_ref()
        .map_or(&[][..], |params| comments.end_of_line_comments_after(params.span.end));
    let line_comment = line_end.last().filter(|comment| comment.is_line());
    let following_line_comment =
        line_comment.and_then(|comment| signature.following_line_comment(comment, f));
    let line_comment_conflicts = following_line_comment.is_some();
    let name_start = signature.name.span().start;
    // A block comment before the result's line comment already flushes the suffix.
    let result_comment_conflicts = following_line_comment.is_some_and(|comment| {
        comment.span.start >= return_type.span().end
            && comment.span.end <= name_start
            && !comments
                .all_comments_in_range(return_type.span().end, comment.span.start)
                .any(Comment::is_block)
    });
    // A block comment inside the result can flush the suffix before the name.
    let result_has_block_comment = line_comment_conflicts
        && comments
            .all_comments_in_range(return_type.span().start, return_type.span().end)
            .any(Comment::is_block);
    // A documentation line stays in the header so it cannot document a later declaration.
    let keeps_documentation = line_comment.is_some_and(Comment::is_documentation);
    let mut header_end = 0;
    // Measured flat, the return type and name reach the `(`, so a break after
    // the type parameters or grouped annotations comes before one inside the
    // return type.
    let measure_flat = signature.type_params.is_some() || annotations_grouped;
    let name_break = NameBreak::new(
        signature.result_keeps_name(&return_type, f),
        measure_flat && !line_comment_conflicts,
    );
    // The return type is measured flat even where the name is not.
    let type_break = match name_break {
        NameBreak::IfNotFits if measure_flat => NameBreak::IfNotFitsFlat,
        name_break => name_break,
    };
    let return_type_breaks = Cell::new(false);
    let has_opening_comment = Cell::new(false);
    let result_through_throws = format_once(|f| {
        let ty = format_once(|f| {
            let ty = format_with(|f| {
                format_content_without_comments_after(&return_type, return_type.span().end, f);
            });
            format_type_before_name(&ty, type_break, f);
        });
        if measure_flat {
            // Outside the group, a comment on its own line does not break the type.
            format_node_leading_comments(return_type.parent(), return_type.span().start, f);
            let ty = ty.memoized();
            return_type_breaks.set(ty.inspect(f).will_break());
            ty.fmt(f);
        } else {
            ty.fmt(f);
        }
        let rest = format_once(|f| {
            let opening_comment =
                (line_comment_conflicts && !keeps_documentation).then_some(&has_opening_comment);
            header_end = format_name_through_throws(f, signature, opening_comment);
        });
        let name = format_once(|f| {
            if result_comment_conflicts {
                line_suffix_boundary().fmt(f);
            }
            format_name_after_type_with_indent(name_start, &rest, name_break, true, f);
        });
        // The name continues the line of the return type's moved type arguments
        // or dimensions.
        let wrapped = return_type.inner().as_type().is_some_and(|ty| type_wraps_line(f, ty));
        format_on_wrapped_line_with_indent(wrapped, true, &name, f);
    });
    let (Some(type_params), Some(type_params_id)) = (&signature.type_params, type_params_id) else {
        result_through_throws.fmt(f);
        return header_end;
    };
    // Outside the group, a line comment after `>` does not break the list. Nor
    // do comments that end that line with a block comment among them: they
    // stay there while the line fits, and `comment_break` breaks before them
    // when it does not.
    let comment_break = line_end
        .iter()
        .any(Comment::is_block)
        .then(|| f.state().group_id("type_parameters_comments"));
    let return_type_start = return_type.span().start;
    // A multiline comment that shares the return type's line already breaks
    // the header after the type parameters.
    let comment_breaks_header = line_end.is_empty()
        && comments
            .same_line_comments_after(type_params.span.end)
            .iter()
            .any(Comment::is_multiline_block);
    let name_moves =
        comments_move_name(comments.comments_in_range(return_type.span().end, name_start));
    // Grouped annotations measure the break before the return type flat too,
    // so they take a line of their own where the header breaks there. The
    // break before comments ending the type parameters' line comes first.
    let return_type_break = if annotations_grouped && comment_break.is_none() {
        NameBreak::IfNotFitsFirstFallback
    } else {
        NameBreak::IfNotFits
    };
    let trailing = format_once(|f| type_params.format_trailing_comments(f)).memoized();
    if comment_break.is_none() {
        trailing.fmt(f);
    }
    let result_through_throws = result_through_throws.memoized();
    let next_line = format_once(|f| {
        // A return type that a comment breaks leaves the header short of its `(`
        // too, so it is formatted first to see whether it breaks. Comments that
        // move the return type keep their own break, which needs them pending.
        if !comments_move_name(f.comments().comments_before(return_type_start)) {
            result_through_throws.inspect(f);
        }
        if keeps_documentation
            || line_comment_conflicts
            || (!comment_breaks_header && (name_moves || return_type_breaks.get()))
        {
            let line = return_type_break.forced_line();
            wrapped_indent(true, &format_args!(line, result_through_throws)).fmt(f);
        } else {
            format_name_after_type_with_indent(
                return_type_start,
                &result_through_throws,
                return_type_break,
                true,
                f,
            );
        }
    })
    .memoized();
    let broken_after = format_once(|f| {
        let Some(comment_break) = comment_break else {
            return next_line.fmt(f);
        };
        // Once `comment_break` breaks, the return type follows the comments on
        // their line, or starts the next after a line comment; otherwise it
        // takes the break after them.
        let after_comments = format_once(|f| {
            if line_comment.is_some() {
                hard_line_break().fmt(f);
            } else {
                space().fmt(f);
            }
            result_through_throws.fmt(f);
        });
        comments_before_break(comment_break, true, &trailing, &after_comments, &next_line).fmt(f);
    });
    let broken_inside = format_once(|f| {
        if comment_break.is_some() {
            trailing.fmt(f);
        }
        if keeps_documentation || (line_comment.is_some() && !line_comment_conflicts) {
            next_line.fmt(f);
        } else {
            if line_comment_conflicts && matches!(name_break, NameBreak::Never) {
                result_through_throws.inspect(f);
            }
            if result_comment_conflicts
                || result_has_block_comment
                || matches!(name_break, NameBreak::Never) && has_opening_comment.get()
            {
                format_wrapped_continuation(
                    soft_line_break_or_space(),
                    &result_through_throws,
                    GroupMode::Flat,
                    true,
                    f,
                );
            } else {
                write!(f, [space(), result_through_throws]);
            }
        }
    });
    write!(
        f,
        [
            if_group_fits_on_line(&broken_after).with_group_id(Some(type_params_id)),
            if_group_breaks(&broken_inside).with_group_id(Some(type_params_id)),
        ]
    );
    header_end
}

/// The name, parameters and `throws` clause. Returns the header's end.
fn format_name_through_throws<'parent, 'a, Name: GetSpan>(
    f: &mut JavaFormatter<'_, 'a>,
    signature: &Signature<'parent, 'a, Name>,
    opening_comment: Option<&Cell<bool>>,
) -> u32
where
    AstNode<'parent, 'a, Name>: Format<'a, JavaFormatContext<'a>>,
{
    let name = &signature.name;
    let name_end = name.span().end;
    let params_start = signature.parameters.span.start;
    format_callee(name, f);
    let params_end = signature.parameters.span.end;
    let head_end = signature
        .dimensions
        .and_then(|dims| dims.last().map(|last| last.span.end))
        .unwrap_or(params_end);
    let clause = FormatDeclarationClause::types("throws", signature.throws);
    format_declaration_header(f, head_end, clause, |f| {
        expand_after_multiline_comment(f, name_end, params_start);
        let list = format_parameter_list(f, &signature.parameters, opening_comment);
        if let Some(dimensions) = signature.dimensions {
            format_array_type_dimensions_with_indent(f, params_end, &dimensions, false, true);
        }
        list
    })
}

/// A comment spanning lines between a method's or element's name and its `(`
/// breaks the header whether the list prints it or the name already has,
/// before a line comment or as a documentation comment.
fn expand_after_multiline_comment(f: &mut JavaFormatter<'_, '_>, name_end: u32, paren: u32) {
    if f.comments().all_comments_in_range(name_end, paren).any(Comment::is_multiline_block) {
        expand_parent().fmt(f);
    }
}

/// An annotation interface element's name, `()` and dimensions, then its
/// `default` clause. The comments between the name and the `(` go where a
/// method's go, as [`format_name_through_throws`] prints them.
fn format_element_name_through_default<'a>(
    element: &AstNode<'_, 'a, AnnotationInterfaceElementDeclaration<'a>>,
    head_end: u32,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let name = element.name();
    let name_end = name.span.end;
    let paren = f.comments().position_after_character(name_end, b'(') - 1;
    format_callee(&name, f);
    let clause = FormatDeclarationClause::default_value(element.default_value());
    format_declaration_header(f, head_end, clause, |f| {
        expand_after_multiline_comment(f, name_end, paren);
        let close_end = f.comments().position_after_character(paren + 1, b')');
        let parentheses = format_empty_parameters(f, Span::new(paren + 1, close_end));
        format_array_type_dimensions_with_indent(
            f,
            close_end,
            &element.post_paren_dimensions(),
            false,
            true,
        );
        parentheses
    });
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, AnnotationInterfaceElementDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let head_end = self.post_paren_dimensions.last().map_or_else(
            || f.comments().position_after_character(self.name.span.end, b')'),
            |dimension| dimension.span.end,
        );
        let content_end = self.default_value.as_ref().map_or(head_end, |value| value.span().end);
        // The name continues the line of the type's moved type arguments or
        // dimensions. Both are indented twice, as a method's are.
        let content = format_once(|f| {
            format_method_modifiers(f, &self.modifiers());
            let name_start = self.name.span.start;
            let stacked = annotations_stack(&self.modifiers);
            let keeps = type_starts_line(&self.modifiers)
                && short_type_keeps_name(&self.ty, name_start, true, f);
            let name_break =
                NameBreak::new(keeps, annotations_measure_name(&self.modifiers, stacked));
            let ty = format_with(|f| {
                let ty = format_with(|f| {
                    format_content_without_comments_after(&self.ty(), self.ty.span().end, f);
                });
                format_type_before_name(&ty, name_break, f);
            });
            // The `default` clause wraps as a method's `throws` clause does.
            let name = format_with(|f| {
                format_node_leading_comments(&self.as_ast_nodes(), name_start, f);
                format_element_name_through_default(self, head_end, f);
            });
            let name = format_with(|f| {
                format_name_after_type_with_indent(name_start, &name, name_break, true, f);
            });
            let name = format_with(|f| {
                format_on_wrapped_line_with_indent(type_wraps_line(f, &self.ty), true, &name, f);
            });
            group(&format_args!(ty, name)).fmt(f);
        });
        format_content_without_comments_after(&content, content_end, f);
        FormatContentWithSemicolon::new(&(), content_end, self.span.end).fmt(f);
    }
}
