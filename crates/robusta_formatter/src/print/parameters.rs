use crate::ast_nodes::AstNode;
use crate::ast_nodes::impls::ast_nodes::format_node_leading_comments;
use crate::formatter::prelude::*;
use crate::formatter::separated::{
    format_delimited_frame, format_empty_brackets, format_opening_bracket,
};
use crate::print::annotations::{format_annotations_before_opener, format_modifiers_inline};
use crate::print::array_dimension::format_array_type_dimensions;
use crate::print::{
    FormatWrite, NameBreak, format_name_after_type, format_qualified_keyword,
    keyword_type_keeps_name,
};
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::statement_body::{
    format_after_comments_before_opener, write_comments_between_blocks,
};
use robusta_allocator::Vec;
use robusta_ast::{
    Annotation, BindingIdentifier, Comment, FormalParameter, FormalParameters, Modifier,
    ReceiverParameter, RecordComponent, RecordHeader,
};
use robusta_formatter_core::{GroupId, format_args};
use robusta_span::{GetSpan, Span};

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, RecordHeader<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        write_comments_between_blocks(f.comments().comments_before(self.span.start), f);
        format_record_header(f, self);
    }
}

/// A record header's `(…)`, with comments as in [`format_parameter_list`].
///
/// Returns the group the header breaks in, which empty parentheses have only
/// around a comment.
pub fn format_record_header<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    header: &AstNode<'_, 'ast, RecordHeader<'ast>>,
) -> Option<GroupId> {
    let components = header.components();
    let Some(first) = components.first() else {
        return format_empty_parameters(f, header.span);
    };
    let group_id = f.state().group_id("record_components");
    let open = format_opening_bracket("(", first.span.start);
    format_delimited_frame(f, open, ")", Some(group_id), |f| {
        f.join_with(&format_args!(",", soft_line_break_or_space())).entries(components.iter());
    });
    Some(group_id)
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, FormalParameters<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        write_comments_between_blocks(f.comments().comments_before(self.span.start), f);
        format_parameter_list(f, self);
    }
}

/// A parameter list's `(…)`, or a concise lambda's parameter. The caller
/// prints the comments before the `(`, or leaves them pending, and they then
/// move after the `(`, as before a call's `(`. An empty list keeps a
/// comment between its delimiters, so `void i(/* empty */)` does not push the
/// comment into the body. A line comment right after the `(` stays on its line,
/// and the list breaks.
///
/// Returns the group the list breaks in, which a concise list does not have,
/// and an empty one has only around a comment.
pub fn format_parameter_list<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    list: &AstNode<'_, 'ast, FormalParameters<'ast>>,
) -> Option<GroupId> {
    let receiver = list.receiver();
    let parameters = list.items();
    if !list.has_parentheses() {
        let parameter = parameters.get(0).expect("a concise lambda parameter");
        parameter.fmt(f);
        return None;
    }
    let Some(first_start) = receiver
        .as_ref()
        .map(|receiver| receiver.span.start)
        .or_else(|| parameters.first().map(|parameter| parameter.span.start))
    else {
        return format_empty_parameters(f, list.span);
    };
    let group_id = f.state().group_id("parameters");
    format_delimited_frame(f, format_opening_bracket("(", first_start), ")", Some(group_id), |f| {
        f.join_with(&format_args!(",", soft_line_break_or_space()))
            .entries(receiver)
            .entries(parameters.iter());
    });
    Some(group_id)
}

/// Whether the comments on the line of the code ending at `start`, a
/// method-like declaration's name or a record's name or type parameters,
/// before its `(` at `paren`, move after the `(`, as before a call's `(`:
/// where they end with a `///` comment, which at the end of the header's line
/// would document the declaration that follows, or with a `//` comment that
/// `line_comment_follows` says another `//` comment would come behind there.
pub fn comments_follow_paren(
    start: u32,
    paren: u32,
    f: &JavaFormatter<'_, '_>,
    line_comment_follows: impl FnOnce(&Comment) -> bool,
) -> bool {
    let Some(last) = f
        .comments()
        .all_comments_in_range(start, paren)
        .take_while(|comment| !comment.preceded_by_newline())
        .last()
    else {
        return false;
    };
    last.is_line() && (last.is_documentation() || line_comment_follows(last))
}

/// Whether the rest of a header's line after the line comment `comment`
/// holds a `//` comment, which would come behind it there, as
/// `Comments::line_comment_after_on_line` finds it, with the line ending after
/// the `{` ending at `brace_end`, or else at `end`. Where the comment moves
/// behind the code at `end`, a `///` comment after it there starts the next
/// line instead, so it does not count.
pub fn line_comment_follows(
    comment: &Comment,
    brace_end: Option<u32>,
    end: u32,
    moved_behind: bool,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    let line_end = brace_end.unwrap_or(end);
    f.comments().line_comment_after_on_line(comment, brace_end, end).is_some_and(|next| {
        !(moved_behind && next.is_documentation() && next.span.start >= line_end)
    })
}

/// The line comment printed last, ending the line of the code from `start`,
/// when it rides past the empty `()` at `paren`.
pub fn line_comment_past_parameters(
    start: u32,
    paren: u32,
    f: &JavaFormatter<'_, '_>,
) -> Option<Comment> {
    f.comments().printed_line_comment_after(start).filter(|comment| {
        comment.span.end <= paren && !comment.preceded_by_newline() && !comment.is_documentation()
    })
}

/// Empty parameter parentheses ending at `span.end`, grouped around a comment
/// so a clause after them can follow a `)` the comment puts on its own line.
///
/// Returns that group, which parentheses without a comment do not have.
pub fn format_empty_parameters(f: &mut JavaFormatter<'_, '_>, span: Span) -> Option<GroupId> {
    let parentheses = format_with(|f| format_empty_brackets(f, "(", ")", span));
    if !f.comments().has_comment_before(span.end) {
        parentheses.fmt(f);
        return None;
    }
    let group_id = f.state().group_id("empty_parameters");
    group(&parentheses).with_group_id(Some(group_id)).fmt(f);
    Some(group_id)
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, FormalParameter<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        Parameter::Formal(*self).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, RecordComponent<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        Parameter::Record(*self).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ReceiverParameter<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_receiver_parameter(f, self);
    }
}

fn format_receiver_parameter<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    receiver: &AstNode<'_, 'ast, ReceiverParameter<'ast>>,
) {
    format_modifiers_inline(f, &receiver.modifiers());
    format_content_without_comments_after(&receiver.ty(), receiver.ty.span().end, f);
    if let Some(qualifier) = receiver.qualifier() {
        let qualified = format_once(|f| format_qualified_keyword(f, &qualifier, "this"));
        format_name_after_type(qualifier.span().start, &qualified, NameBreak::IfNotFits, f);
    } else {
        let this_start = f.comments().position_after_character(receiver.ty.span().end, b't') - 1;
        let this = format_once(|f| {
            format_node_leading_comments(&receiver.as_ast_nodes(), this_start, f);
            "this".fmt(f);
        });
        format_name_after_type(this_start, &this, NameBreak::IfNotFits, f);
    }
}

enum Parameter<'parent, 'a> {
    Formal(AstNode<'parent, 'a, FormalParameter<'a>>),
    Record(AstNode<'parent, 'a, RecordComponent<'a>>),
}

impl<'a> Parameter<'_, 'a> {
    fn modifiers(&self) -> AstNode<'_, 'a, Vec<'a, Modifier<'a>>> {
        match self {
            Self::Formal(node) => node.modifiers(),
            Self::Record(node) => node.modifiers(),
        }
    }

    /// Formats the type and returns where it ends, or `None` for an untyped
    /// lambda parameter.
    fn format_type(&self, f: &mut JavaFormatter<'_, 'a>) -> Option<u32> {
        match self {
            Self::Formal(node) => node.ty().map(|ty| {
                let end = ty.span().end;
                format_content_without_comments_after(&ty, end, f);
                end
            }),
            Self::Record(node) => {
                let ty = node.ty();
                let end = ty.span().end;
                format_content_without_comments_after(&ty, end, f);
                Some(end)
            }
        }
    }

    fn varargs(&self) -> bool {
        match self {
            Self::Formal(node) => node.varargs,
            Self::Record(node) => node.varargs,
        }
    }

    fn varargs_annotations(&self) -> AstNode<'_, 'a, Vec<'a, Annotation<'a>>> {
        match self {
            Self::Formal(node) => node.varargs_annotations(),
            Self::Record(node) => node.varargs_annotations(),
        }
    }

    fn name(&self) -> AstNode<'_, 'a, BindingIdentifier<'a>> {
        match self {
            Self::Formal(node) => node.name(),
            Self::Record(node) => node.name(),
        }
    }

    /// Where the name moves below the type: never after a type with nothing
    /// before it that [keeps the name](keyword_type_keeps_name).
    fn name_break(&self, f: &JavaFormatter<'_, 'a>) -> NameBreak {
        let ty = match self {
            Self::Formal(node) => node.ty.as_ref().and_then(|ty| ty.as_type()),
            Self::Record(node) => Some(&node.ty),
        };
        let keeps = self.modifiers().is_empty()
            && !self.varargs()
            && ty.is_some_and(|ty| keyword_type_keeps_name(ty, self.name().span.start, false, f));
        if keeps { NameBreak::Never } else { NameBreak::IfNotFits }
    }
}

impl<'a> Format<'a, JavaFormatContext<'a>> for Parameter<'_, 'a> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let name = self.name();
        format_modifiers_inline(f, &self.modifiers());
        let type_end = self.format_type(f);
        if let Some(type_end) = type_end
            && self.varargs()
        {
            format_varargs(f, type_end, &self.varargs_annotations());
        }
        let name_and_dims = format_with(|f| {
            if let Self::Formal(node) = self
                && !node.dims.is_empty()
            {
                format_content_without_comments_after(&name, name.span.end, f);
                format_array_type_dimensions(f, name.span.end, &node.dims());
            } else {
                name.fmt(f);
            }
        });
        if type_end.is_some() {
            format_name_after_type(name.span.start, &name_and_dims, self.name_break(f), f);
        } else {
            name_and_dims.fmt(f);
        }
    }
}

/// An ellipsis and its annotations. The comments before the first annotation
/// lead it.
pub fn format_varargs<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    type_end: u32,
    annotations: &AstNode<'_, 'a, Vec<'a, Annotation<'a>>>,
) {
    if annotations.is_empty() {
        format_after_comments_before_opener(type_end, b'.', &"...", f);
    } else {
        space().fmt(f);
        format_annotations_before_opener(f, annotations, b'.', &"...", false);
    }
}
