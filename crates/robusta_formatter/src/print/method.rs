use crate::ast_nodes::AstNode;
use crate::ast_nodes::impls::ast_nodes::{
    format_child_trailing_comments, format_node_leading_comments,
};
use crate::formatter::prelude::*;
use crate::formatter::trivia::{
    FormatTrailingComments, comments_before_break, format_documentation_comments_before,
};
use crate::print::annotations::{
    format_modifiers_stacked, stacked_modifiers_wrap_line, type_starts_line,
};
use crate::print::array_dimension::{format_array_type_dimensions_with_indent, type_wraps_line};
use crate::print::class::{FormatDeclarationClause, format_declaration_header};
use crate::print::parameters::{
    comments_follow_paren, format_empty_parameters, format_parameter_list, line_comment_follows,
    line_comment_past_parameters,
};
use crate::print::semicolon::FormatContentWithSemicolon;
use crate::print::{
    FormatWrite, NameBreak, comments_move_name, format_name_after_type_with_indent,
    keyword_type_keeps_name, keyword_width_keeps_name,
};
use crate::utils::braced_body::format_head_body;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::statement_body::{
    format_on_wrapped_line, format_on_wrapped_line_with_indent, write_comments_between_blocks,
};
use robusta_allocator::Vec;
use robusta_ast::{
    AnnotationInterfaceElementDeclaration, ArrayTypeDimension, Block, Comment,
    CompactConstructorDeclaration, ConstructorDeclaration, FormalParameters, MethodDeclaration,
    MethodResult, Modifier, Type, TypeParameters,
};
use robusta_formatter_core::{FormatElements, format_args, write};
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
            signature.format_body(body, f);
            signature.mark_name_comment_moved_behind(f);
        } else {
            // The header, already printed, is the content before the `;`.
            FormatContentWithSemicolon::new(&(), header_end, method.span.end)
                .with_riding_comment(signature.name_comment_past_end(f))
                .fmt(f);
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
            signature.format_body(body, f);
        }
        signature.mark_name_comment_moved_behind(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, CompactConstructorDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        format_modifiers_stacked(f, &self.modifiers());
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
    /// The line comment that ends the line of the name, or of a constructor's
    /// type parameters, when it rides past an empty `()`.
    fn name_comment_past_parameters(&self, f: &JavaFormatter<'_, '_>) -> Option<Comment> {
        let parameters = &self.parameters;
        if parameters.receiver.is_some() || !parameters.items.is_empty() {
            return None;
        }
        if (self.return_type.is_none() && self.type_params.is_some() && self.name_moves(f))
            || self.comments_follow_paren(f)
        {
            return None;
        }
        line_comment_past_parameters(self.comments_start(f), parameters.span.start, f)
    }

    /// Where the comments that trail the name start: after a constructor's
    /// type parameters, unless its name moves, or else after the name.
    fn comments_start(&self, f: &JavaFormatter<'_, '_>) -> u32 {
        match (&self.return_type, &self.type_params) {
            (None, Some(type_params)) if !self.name_moves(f) => type_params.span.end,
            _ => self.name.span().end,
        }
    }

    /// [`comments_follow_paren`] for the comments on the line of the name, or
    /// of a constructor's type parameters.
    fn comments_follow_paren(&self, f: &JavaFormatter<'_, '_>) -> bool {
        comments_follow_paren(self.comments_start(f), self.parameters.span.start, f, |last| {
            self.line_comment_follows(last, f)
        })
    }

    /// [`line_comment_follows`] on the header's line, which ends after the `{`
    /// of a body that holds statements, or else at the declaration's end,
    /// where a `///` comment behind the line comment that
    /// [`Self::name_comment_past_end`] finds riding there does not count.
    fn line_comment_follows(&self, comment: &Comment, f: &JavaFormatter<'_, '_>) -> bool {
        let brace_end = self
            .body
            .filter(|body| !body.statements.is_empty())
            .map(|body| f.comments().position_after_character(body.span.start, b'{'));
        let moved_behind = self.ends_after_empty_parameters()
            && (self.return_type.is_none() || comment.span.start > self.name.span().start);
        line_comment_follows(comment, brace_end, self.end, moved_behind, f)
    }

    /// Whether a constructor's name moves to the line after its type
    /// parameters, as after a return type: where a comment before it would
    /// move a name after a type, other than a `//` comment ending their line,
    /// which rides past the name. In front of such a line comment, the name
    /// also moves where it would bring another comment onto that line: the
    /// block comment after it, which stays before the `(`, or a `//` comment
    /// later on the header's line.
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
        before_name().last().is_some_and(|comment| {
            rides(comment)
                && (comments
                    .all_comments_in_range(name.end, self.parameters.span.start)
                    .next()
                    .is_some_and(|comment| comment.is_block() && !comment.preceded_by_newline())
                    || self.line_comment_follows(comment, f))
        })
    }

    /// Whether `result` [keeps the name](keyword_width_keeps_name) where it
    /// starts its line: after annotations alone, or after type parameters,
    /// whose line breaks before it where the name does not fit there too.
    fn result_keeps_name(&self, result: &MethodResult<'_>, f: &JavaFormatter<'_, '_>) -> bool {
        let name_start = self.name.span().start;
        (self.type_params.is_some() || type_starts_line(f, &self.modifiers, true))
            && match result {
                MethodResult::Void(void) => {
                    keyword_width_keeps_name("void".len(), void.span.start, name_start, true, f)
                }
                _ => result
                    .as_type()
                    .is_some_and(|ty| keyword_type_keeps_name(ty, name_start, true, f)),
            }
    }

    /// Whether an empty body or a `;` follows an empty `()` with no `throws`
    /// clause, so no line breaks between them and the `()`.
    fn ends_after_empty_parameters(&self) -> bool {
        self.parameters.receiver.is_none()
            && self.parameters.items.is_empty()
            && self.throws.is_empty()
            && self.body.is_none_or(|body| body.statements.is_empty())
    }

    /// Print `body` after the header. The name's line comment that rides past
    /// the `()` to the `{` moves behind it, so the comments before the `{`
    /// move with it.
    fn format_body<'a>(&self, body: &AstNode<'_, 'a, Block<'a>>, f: &mut JavaFormatter<'_, 'a>) {
        if self.throws.is_empty()
            && let Some(comment) = self.name_comment_past_parameters(f)
        {
            let brace_end = f.comments().position_after_character(body.span.start, b'{');
            f.context_mut()
                .comments_mut()
                .mark_line_comment_moved_behind(brace_end, brace_end, &comment);
        }
        format_head_body(body, f);
    }

    /// [`Self::name_comment_past_parameters`] where
    /// [`Self::ends_after_empty_parameters`], so it rides past the declaration's
    /// end.
    fn name_comment_past_end(&self, f: &JavaFormatter<'_, '_>) -> Option<Comment> {
        self.ends_after_empty_parameters().then(|| self.name_comment_past_parameters(f)).flatten()
    }

    /// Record [`Self::name_comment_past_end`] as moved behind the declaration.
    fn mark_name_comment_moved_behind(&self, f: &mut JavaFormatter<'_, '_>) {
        if let Some(comment) = self.name_comment_past_end(f) {
            f.context_mut()
                .comments_mut()
                .mark_line_comment_moved_behind(self.end, self.end, &comment);
        }
    }
}

/// Returns the end of the header, where the body or `;` follows. The code
/// after the modifiers continues the line a comment before the `(` of an
/// annotation among them wraps.
fn format_signature<'parent, 'a, Name: GetSpan>(
    f: &mut JavaFormatter<'_, 'a>,
    signature: &Signature<'parent, 'a, Name>,
) -> u32
where
    AstNode<'parent, 'a, Name>: Format<'a, JavaFormatContext<'a>>,
{
    format_modifiers_stacked(f, &signature.modifiers);
    let wrapped = stacked_modifiers_wrap_line(f, &signature.modifiers);
    let mut header_end = 0;
    let rest = format_once(|f| header_end = format_signature_after_modifiers(f, signature));
    format_on_wrapped_line(wrapped, &rest, f);
    header_end
}

/// [`format_signature`] from the type parameters, the return type or the name.
fn format_signature_after_modifiers<'parent, 'a, Name: GetSpan>(
    f: &mut JavaFormatter<'_, 'a>,
    signature: &Signature<'parent, 'a, Name>,
) -> u32
where
    AstNode<'parent, 'a, Name>: Format<'a, JavaFormatContext<'a>>,
{
    let Some(return_type) = signature.return_type else {
        let Some(type_params) = &signature.type_params else {
            return format_name_through_throws(f, signature);
        };
        if !signature.name_moves(f) {
            type_params.fmt(f);
            space().fmt(f);
            return format_name_through_throws(f, signature);
        }
        // The name moves to the next line, as after a return type.
        let name_start = signature.name.span().start;
        format_content_without_comments_after(type_params, type_params.span.end, f);
        let mut header_end = 0;
        let rest = format_once(|f| header_end = format_name_through_throws(f, signature));
        format_name_after_type_with_indent(name_start, &rest, NameBreak::IfNotFits, true, f);
        return header_end;
    };
    let mut header_end = 0;
    // Measured flat, the return type and name reach the `(`, so a break after
    // the type parameters comes before one inside the return type.
    let measure_flat = signature.type_params.is_some();
    let name_break = if signature.result_keeps_name(&return_type, f) {
        NameBreak::Never
    } else if measure_flat {
        NameBreak::IfNotFitsFlat
    } else {
        NameBreak::IfNotFits
    };
    let return_type_breaks = Cell::new(false);
    let result_through_throws = format_once(|f| {
        let ty = format_once(|f| {
            format_content_without_comments_after(&return_type, return_type.span().end, f);
        });
        if measure_flat {
            // Outside the group, a comment that starts a line does not break the type.
            format_node_leading_comments(return_type.parent(), return_type.span().start, f);
            let ty = group(&ty).measure_flat().memoized();
            return_type_breaks.set(ty.inspect(f).will_break());
            ty.fmt(f);
        } else {
            ty.fmt(f);
        }
        let rest = format_once(|f| header_end = format_name_through_throws(f, signature));
        let name_start = signature.name.span().start;
        let name = format_once(|f| {
            format_name_after_type_with_indent(name_start, &rest, name_break, true, f);
        });
        // The name continues the line of the return type's moved type arguments
        // or dimensions.
        let wrapped = return_type.inner().as_type().is_some_and(|ty| type_wraps_line(f, ty));
        format_on_wrapped_line_with_indent(wrapped, true, &name, f);
    });
    let Some(type_params) = &signature.type_params else {
        result_through_throws.fmt(f);
        return header_end;
    };
    // The header breaks after type parameters that fit on their line.
    let type_params_id = f.state().group_id("type_parameters");
    let type_params_only = format_once(|f| {
        format_content_without_comments_after(type_params, type_params.span.end, f);
    });
    write!(f, [group(&type_params_only).with_group_id(Some(type_params_id))]);
    // Outside the group, a line comment after `>` does not break the list. Nor
    // do comments that end that line with a block comment among them: they
    // stay there while the line fits, and `comment_break` breaks before them
    // when it does not.
    let comments = f.comments();
    let line_end = comments.end_of_line_comments_after(type_params.span.end);
    let comment_break = line_end
        .iter()
        .any(Comment::is_block)
        .then(|| f.state().group_id("type_parameters_comments"));
    let ends_with_line_comment = line_end.last().is_some_and(Comment::is_line);
    let return_type_start = return_type.span().start;
    let name_start = signature.name.span().start;
    // A multiline comment that shares the return type's line already breaks
    // the header after the type parameters.
    let comment_breaks_header = line_end.is_empty()
        && comments
            .same_line_comments_after(type_params.span.end)
            .iter()
            .any(Comment::is_multiline_block);
    let name_moves =
        comments_move_name(comments.comments_in_range(return_type.span().end, name_start));
    let line_comment_conflicts = line_end
        .last()
        .is_some_and(|comment| comment.is_line() && signature.line_comment_follows(comment, f));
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
        if line_comment_conflicts
            || (!comment_breaks_header && (name_moves || return_type_breaks.get()))
        {
            wrapped_indent(true, &format_args!(hard_line_break(), result_through_throws)).fmt(f);
        } else {
            format_name_after_type_with_indent(
                return_type_start,
                &result_through_throws,
                NameBreak::IfNotFits,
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
            if ends_with_line_comment {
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
        if ends_with_line_comment && !line_comment_conflicts {
            // Measure the header before letting the line comment ride.
            next_line.fmt(f);
        } else {
            write!(f, [space(), result_through_throws]);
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
) -> u32
where
    AstNode<'parent, 'a, Name>: Format<'a, JavaFormatContext<'a>>,
{
    let name = &signature.name;
    let name_end = name.span().end;
    let params_start = signature.parameters.span.start;
    format_content_without_comments_after(name, name_end, f);
    // Otherwise the parameter list prints the comments after its `(`.
    let comments_stay = !signature.comments_follow_paren(f);
    if comments_stay {
        name.format_trailing_comments(f);
        format_documentation_comments_before(name_end, params_start, f);
    }
    let params_end = signature.parameters.span.end;
    let head_end = signature
        .dimensions
        .and_then(|dims| dims.last().map(|last| last.span.end))
        .unwrap_or(params_end);
    let clause = FormatDeclarationClause::types("throws", signature.throws);
    format_declaration_header(f, head_end, clause, |f| {
        expand_after_multiline_comment(f, name_end, params_start);
        if comments_stay {
            write_comments_between_blocks(f.comments().comments_before(params_start), f);
        }
        let list = format_parameter_list(f, &signature.parameters);
        if let Some(dimensions) = signature.dimensions {
            let comment = signature.name_comment_past_parameters(f);
            format_dimensions_after_parameters(f, comment, params_end, &dimensions);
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

/// A method's or element's obsolete dimensions after its `()` ending at
/// `params_end`. The line comment `riding` past the `()` also rides past each
/// `[]` before the next comment, so it moves behind the last of them.
fn format_dimensions_after_parameters<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    riding: Option<Comment>,
    params_end: u32,
    dimensions: &AstNode<'_, 'a, Vec<'a, ArrayTypeDimension<'a>>>,
) {
    if let Some(comment) = riding {
        let end = dimensions
            .iter()
            .take_while(|dimension| !f.comments().has_comment_before(dimension.span.end))
            .last()
            .map_or(params_end, |dimension| dimension.span.end);
        f.context_mut().comments_mut().mark_line_comment_moved_behind(end, end, &comment);
    }
    format_array_type_dimensions_with_indent(f, params_end, dimensions, false, true);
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
    let paren = element_paren(element, f);
    format_content_without_comments_after(&name, name_end, f);
    // Otherwise the parentheses print the comments after their `(`.
    let comments_stay = !element_comments_follow_paren(element, paren, f);
    let line = f.comments().comments_before(paren);
    if comments_stay && comments_ride_past_parameters(line) {
        // Riding behind the `;`, the line comment ends the line there as one
        // written before the `;` does, without breaking the group around the
        // type and name.
        FormatTrailingComments::Dangling(line).fmt(f);
    } else if comments_stay {
        format_child_trailing_comments(&element.as_ast_nodes(), name.span, paren, f);
        format_documentation_comments_before(name_end, paren, f);
    }
    let clause = FormatDeclarationClause::default_value(element.default_value());
    format_declaration_header(f, head_end, clause, |f| {
        expand_after_multiline_comment(f, name_end, paren);
        if comments_stay {
            write_comments_between_blocks(f.comments().comments_before(paren), f);
        }
        let close_end = f.comments().position_after_character(paren + 1, b')');
        let parentheses = format_empty_parameters(f, Span::new(paren + 1, close_end));
        let comment = element_name_comment_past_parameters(element, f);
        format_dimensions_after_parameters(f, comment, close_end, &element.post_paren_dimensions());
        parentheses
    });
}

/// Whether `comments`, all those between an element's name and its `(`, stay
/// on the name's line and end with the line comment that
/// [`element_name_comment_past_parameters`] finds riding past the `()`.
fn comments_ride_past_parameters(comments: &[Comment]) -> bool {
    comments.last().is_some_and(|last| last.is_line() && !last.is_documentation())
        && !comments.iter().any(Comment::preceded_by_newline)
}

/// The start of an annotation interface element's `()`.
fn element_paren(
    element: &AstNode<'_, '_, AnnotationInterfaceElementDeclaration<'_>>,
    f: &JavaFormatter<'_, '_>,
) -> u32 {
    f.comments().position_after_character(element.name.span.end, b'(') - 1
}

/// [`comments_follow_paren`] for the comments on the line of an element's
/// name, which runs to its `;`. Its `()` are empty, so a line comment that
/// rides past them moves behind the `;`, and a `///` comment after the `;`
/// does not count.
fn element_comments_follow_paren(
    element: &AstNode<'_, '_, AnnotationInterfaceElementDeclaration<'_>>,
    paren: u32,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    let end = element.span.end;
    comments_follow_paren(element.name.span.end, paren, f, |last| {
        line_comment_follows(last, None, end, true, f)
    })
}

/// The line comment that ends the line of an element's name and rides past
/// its `()`, as [`Signature::name_comment_past_parameters`] finds a method's.
fn element_name_comment_past_parameters(
    element: &AstNode<'_, '_, AnnotationInterfaceElementDeclaration<'_>>,
    f: &JavaFormatter<'_, '_>,
) -> Option<Comment> {
    let paren = element_paren(element, f);
    if element_comments_follow_paren(element, paren, f) {
        return None;
    }
    line_comment_past_parameters(element.name.span.end, paren, f)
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
            format_modifiers_stacked(f, &self.modifiers());
            let wrapped = stacked_modifiers_wrap_line(f, &self.modifiers);
            let name_start = self.name.span.start;
            let ty = format_with(|f| {
                format_content_without_comments_after(&self.ty(), self.ty.span().end, f);
            });
            // The `default` clause wraps as a method's `throws` clause does.
            let name = format_with(|f| {
                format_node_leading_comments(&self.as_ast_nodes(), name_start, f);
                format_element_name_through_default(self, head_end, f);
            });
            let name_break = if type_starts_line(f, &self.modifiers, true)
                && keyword_type_keeps_name(&self.ty, name_start, true, f)
            {
                NameBreak::Never
            } else {
                NameBreak::IfNotFits
            };
            let name = format_with(|f| {
                format_name_after_type_with_indent(name_start, &name, name_break, true, f);
            });
            let name = format_with(|f| {
                format_on_wrapped_line_with_indent(type_wraps_line(f, &self.ty), true, &name, f);
            });
            // The type continues the line a comment before the `(` of an
            // annotation among the modifiers wraps, as a method's does.
            format_on_wrapped_line(wrapped, &group(&format_args!(ty, name)), f);
        });
        format_content_without_comments_after(&content, content_end, f);
        // The name's line comment that rides past the `()` and any `default`
        // value moves behind the `;`, as a method's does.
        FormatContentWithSemicolon::new(&(), content_end, self.span.end)
            .with_riding_comment(element_name_comment_past_parameters(self, f))
            .fmt(f);
    }
}
