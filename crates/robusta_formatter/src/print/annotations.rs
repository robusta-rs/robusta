use std::ops::Range;

use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::formatter::trivia::format_leading_comments;
use crate::print::FormatWrite;
use crate::print::array_element_list::can_concisely_print_array_list;
use crate::print::array_initializer::FormatArrayInitializer;
use crate::print::call_like_expression::arguments::{
    Argument, can_group_array_argument, can_group_expression_argument, format_arguments,
    has_comment_around_last_argument,
};
use crate::print::lambda_expression::GroupedCallArgumentLayout;
use crate::utils::assignment_like::AssignmentLike;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::list_rows::list_row_width;
use crate::utils::statement_body::{
    comment_ends_line_before_opener, format_after_comments_before_opener_with_indent, format_callee,
};
use robusta_allocator::Vec;
use robusta_ast::{
    Annotation, AnnotationArgument, ElementValue, ElementValueArrayInitializer, ElementValuePair,
    Expression, KeywordModifier, LambdaExpression, Modifier,
};
use robusta_formatter_core::write;
use robusta_span::{GetSpan, Span};

fn format_inline_modifiers<'parent, 'ast: 'parent>(
    f: &mut JavaFormatter<'_, 'ast>,
    modifiers: impl IntoIterator<Item = AstNode<'parent, 'ast, Modifier<'ast>>>,
) {
    let mut modifiers = modifiers.into_iter().peekable();
    while let Some(modifier) = modifiers.next() {
        if modifiers.peek().is_none() && modifier.as_annotation().is_some() {
            format_annotation_prefix(f, [modifier], None);
        } else {
            format_inline_nodes(f, [modifier]);
        }
    }
}

/// Print `nodes` through their generated passes, each followed by a space, or
/// by a line break when its trailing pass printed a line comment, which rides a
/// line suffix and would otherwise print past the code that follows. A
/// `line_suffix_boundary` would fail the fit measurement of an annotation's
/// arguments and expand them. The comments from the first that starts a line
/// lead the code that follows, which can be a keyword with no leading pass.
pub fn format_inline_nodes<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    nodes: impl IntoIterator<Item = impl Format<'ast, JavaFormatContext<'ast>> + GetSpan>,
) {
    for node in nodes {
        let leading = comment_starting_line_after(node.span().end, f);
        let ends_line = format_node_ending_line(f, &node, leading.map(|(start, _)| start));
        let code_start = leading.map(|(_, code_start)| code_start);
        if ends_line || code_start.is_some_and(|start| f.comments().lead_on_own_line(start)) {
            hard_line_break().fmt(f);
        } else {
            space().fmt(f);
        }
        if let Some(code_start) = code_start {
            format_leading_comments(Span::empty(code_start)).fmt(f);
        }
    }
}

/// Print `node` with the comments that trail it, up to one starting at
/// `leading_start` that leads the code after it, and return whether a line
/// comment among them must end the line.
fn format_node_ending_line<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    node: &(impl Format<'ast, JavaFormatContext<'ast>> + GetSpan),
    leading_start: Option<u32>,
) -> bool {
    let printed = f.comments().printed_comments().len();
    match leading_start {
        Some(start) => format_content_without_comments_after(node, start, f),
        None => node.fmt(f),
    }
    let end = node.span().end;
    // A comment hoisted ahead of the statement was printed before the node.
    f.comments().printed_comments()[printed..]
        .iter()
        .any(|comment| comment.span.start >= end && comment.is_line())
}

/// Format the modifiers of a type pattern directly after `instanceof` or
/// `case`, then `rest`, the pattern's type and name. The first annotation
/// stays on the keyword's line, and a line break the source has after an
/// annotation gives it no line of its own. Where the pattern, with the
/// annotations on that line, would break before its name, `rest` starts the
/// next line instead. Where the annotations do not fit on that line either,
/// each after the first takes a line of its own as well. These lines are
/// indented twice past the keyword's line where `double` is set. A comment
/// that starts a line after the last modifier leads the code after it, which
/// stays on the comment's line, as after a declaration's annotations.
pub fn format_pattern_modifiers<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    modifiers: &AstNode<'_, 'ast, Vec<'ast, Modifier<'ast>>>,
    double: bool,
    rest: &impl Format<'ast, JavaFormatContext<'ast>>,
) {
    let lead = leading_annotation_count(modifiers);
    if lead == 0 {
        format_inline_modifiers(f, modifiers.iter());
        rest.fmt(f);
        return;
    }
    let leading_rest = (lead == modifiers.len())
        .then(|| comment_starting_line_after(modifiers[lead - 1].span().end, f))
        .flatten();
    let content = format_once(|f| {
        let mut annotations = modifiers.iter().take(lead).enumerate();
        let format_annotation =
            |f: &mut JavaFormatter<'_, 'ast>, (index, annotation)| match leading_rest {
                Some((comment_start, _)) if index + 1 == lead => {
                    format_content_without_comments_after(&annotation, comment_start, f);
                    true
                }
                _ => format_node_ending_line(f, &annotation, None),
            };
        let first = annotations.next().expect("a leading annotation");
        let mut ends_line = format_annotation(f, first);
        let group_id = (lead > 1).then(|| f.state().group_id("pattern_annotations"));
        if group_id.is_some() {
            let later = format_once(|f| {
                for annotation in annotations {
                    if ends_line { hard_line_break() } else { soft_line_break_or_space() }.fmt(f);
                    ends_line = format_annotation(f, annotation);
                }
            });
            group(&later).with_group_id(group_id).fmt(f);
        }
        let line = soft_line_break_or_space();
        match group_id {
            _ if ends_line => hard_line_break().fmt(f),
            Some(id) => write!(
                f,
                [
                    // Without expanding the groups around it, which break too
                    // wherever the annotations do.
                    if_group_breaks(&hard_line_break().without_expand_parent())
                        .with_group_id(Some(id)),
                    if_group_fits_on_line(&group(&line)).with_group_id(Some(id))
                ]
            ),
            None => group(&line).fmt(f),
        }
        if let Some((_, code_start)) = leading_rest {
            format_leading_comments(Span::empty(code_start)).fmt(f);
        }
        format_inline_modifiers(f, modifiers.iter().skip(lead));
        rest.fmt(f);
    });
    wrapped_indent(double, &content).fmt(f);
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, KeywordModifier> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        self.kind.as_str().fmt(f);
    }
}

/// Type-use annotations before what they annotate.
pub fn format_type_annotations<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    annotations: &AstNode<'_, 'a, Vec<'a, Annotation<'a>>>,
) {
    format_annotation_prefix(f, annotations.iter(), None);
}

/// Print type-use annotations and an opener, with the final gap's comments
/// handled by the opener's wrapped-line formatter.
pub fn format_annotations_before_opener<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    annotations: &AstNode<'_, 'a, Vec<'a, Annotation<'a>>>,
    opener: u8,
    code: &impl Format<'a, JavaFormatContext<'a>>,
    double: bool,
) {
    let Some(last) = annotations.iter().last() else {
        code.fmt(f);
        return;
    };
    format_inline_nodes(f, annotations.iter().take(annotations.len() - 1));
    let end = last.span.end;
    format_content_without_comments_after(&last, end, f);
    let spaced = !comment_ends_line_before_opener(end, f);
    let code = format_with(|f| write!(f, [maybe_space(spaced), code]));
    format_after_comments_before_opener_with_indent(end, opener, &code, double, f);
}

pub fn format_modifiers_stacked<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    modifiers: &AstNode<'_, 'ast, Vec<'ast, Modifier<'ast>>>,
) {
    let lead = leading_annotation_count(modifiers);
    format_annotation_prefix(f, modifiers.iter().take(lead), Some(hard_line_break()));
    format_inline_modifiers(f, modifiers.iter().skip(lead));
}

pub fn format_annotations_stacked<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    annotations: &AstNode<'_, 'ast, Vec<'ast, Annotation<'ast>>>,
) {
    format_annotation_prefix(f, annotations.iter(), Some(hard_line_break()));
}

fn leading_annotation_count(modifiers: &[Modifier<'_>]) -> usize {
    modifiers.iter().take_while(|modifier| matches!(modifier, Modifier::Annotation(_))).count()
}

/// Format the modifiers of a method or constructor, whose leading annotations
/// [stack](annotations_stack) or are [grouped](format_modifiers_grouped).
pub fn format_method_modifiers<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    modifiers: &AstNode<'_, 'ast, Vec<'ast, Modifier<'ast>>>,
) {
    if annotations_stack(modifiers) {
        format_modifiers_stacked(f, modifiers);
    } else {
        format_modifiers_grouped(f, modifiers);
    }
}

/// Whether the leading annotations of a method or constructor each take a
/// line of their own: there is more than one, or one with arguments.
pub fn annotations_stack(modifiers: &[Modifier<'_>]) -> bool {
    match &modifiers[..leading_annotation_count(modifiers)] {
        [] => false,
        [Modifier::Annotation(annotation)] => {
            annotation.args.as_ref().is_some_and(|args| !args.is_empty())
        }
        _ => true,
    }
}

/// Whether [grouped](format_modifiers_grouped) leading annotations come
/// before the type of a declaration, so the type and the name after it are
/// measured flat with them, and they break where the name would.
pub fn annotations_measure_name(modifiers: &[Modifier<'_>], stacked: bool) -> bool {
    !stacked && leading_annotation_count(modifiers) > 0
}

/// Format the modifiers of a declaration other than a package, module, or
/// type declaration, or a method or constructor whose annotations
/// [stack](annotations_stack). Its leading annotations form a group of their
/// own, which puts each on its own line when one is followed by a line break
/// in the source, or when their line does not fit up to the declaration's
/// first line break, measured past its name where
/// [`annotations_measure_name`] holds.
pub fn format_modifiers_grouped<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    modifiers: &AstNode<'_, 'ast, Vec<'ast, Modifier<'ast>>>,
) {
    let lead = leading_annotation_count(modifiers);
    if lead > 0 {
        let should_expand = annotation_ends_line(f, &modifiers[..lead]);
        format_annotation_group(f, modifiers.iter().take(lead), should_expand);
    }
    format_inline_modifiers(f, modifiers.iter().skip(lead));
}

/// Format the annotations a type parameter starts with, grouped as
/// [`format_modifiers_grouped`] groups a declaration's leading annotations.
pub fn format_annotations_grouped<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    annotations: &AstNode<'_, 'ast, Vec<'ast, Annotation<'ast>>>,
) {
    if !annotations.is_empty() {
        let should_expand = annotation_ends_line(f, annotations);
        format_annotation_group(f, annotations.iter(), should_expand);
    }
}

/// `annotations` as a group of their own, each followed by a line break where
/// the group breaks or `should_expand` is set, and by a space otherwise.
fn format_annotation_group<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    annotations: impl IntoIterator<Item = impl Format<'ast, JavaFormatContext<'ast>> + GetSpan>,
    should_expand: bool,
) {
    let annotations = format_once(|f| {
        format_annotation_prefix(f, annotations, Some(soft_line_break_or_space()));
    });
    write!(f, [group(&annotations).should_expand(should_expand)]);
}

/// Whether one of the leading annotations `lead` is followed by a line break
/// in the source.
fn annotation_ends_line(f: &JavaFormatter<'_, '_>, lead: &[impl GetSpan]) -> bool {
    let source = f.source_text();
    lead.iter().any(|annotation| source.ends_line(annotation.span().end))
}

/// Whether the type after `modifiers` starts its line where it does not fit
/// after them: they are only annotations, which [stack](format_modifiers_stacked)
/// or [break](format_modifiers_grouped) before the type where the line
/// through the name does not fit.
pub fn type_starts_line(modifiers: &[Modifier<'_>]) -> bool {
    leading_annotation_count(modifiers) == modifiers.len()
}

/// Annotations before the rest of a declaration, each printing its own
/// comments and followed by `separator`.
///
/// A comment that starts a line after the last annotation leads the code
/// after it, which stays on the comment's line, with no blank line before it:
///
/// ```java
/// @Deprecated
/// /* package */ void f() {}
/// ```
fn format_annotation_prefix<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    annotations: impl IntoIterator<Item = impl Format<'ast, JavaFormatContext<'ast>> + GetSpan>,
    separator: Option<Line>,
) {
    let mut annotations = annotations.into_iter().peekable();
    while let Some(annotation) = annotations.next() {
        if annotations.peek().is_none()
            && let Some((comment_start, code_start)) =
                comment_starting_line_after(annotation.span().end, f)
        {
            format_content_without_comments_after(&annotation, comment_start, f);
            hard_line_break().fmt(f);
            format_leading_comments(Span::empty(code_start)).fmt(f);
        } else if let Some(separator) = separator {
            write!(f, [annotation, separator]);
        } else {
            format_inline_nodes(f, [annotation]);
        }
    }
}

/// The start of the first pending comment that starts a line between `end`
/// and the next token, and that token's start.
fn comment_starting_line_after(end: u32, f: &JavaFormatter<'_, '_>) -> Option<(u32, u32)> {
    let code_start = f.comments().token_start_after(end);
    f.comments()
        .comments_before(code_start)
        .iter()
        .find(|comment| comment.span.start >= end && comment.preceded_by_newline())
        .map(|comment| (comment.span.start, code_start))
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, Annotation<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        "@".fmt(f);
        let name = self.name();
        if let Some(args) = self.args() {
            format_callee(&name, f);
            format_arguments(f, &args, self.span.end);
        } else {
            format_content_without_comments_after(&name, name.span().end, f);
        }
    }
}

impl<'a> Argument<'a> for AnnotationArgument<'a> {
    /// An annotation's values are constants, never functions.
    fn is_function_composition(_arguments: &[Self]) -> bool {
        false
    }

    /// Only a single-element annotation's value can group, as a call's lone
    /// argument does: a pair groups as little as an assignment, and pairs are
    /// the only entries of a longer list. An array of values groups as an
    /// array creation's initializer does.
    fn grouped_layout(
        arguments: &AstNode<'_, 'a, Vec<'a, Self>>,
        range: Range<usize>,
        f: &JavaFormatter<'_, 'a>,
    ) -> Option<GroupedCallArgumentLayout> {
        let [value] = &arguments[range] else {
            return None;
        };
        let can_group = match value {
            AnnotationArgument::Array(array) => {
                can_group_array_argument(array.span, array.values.is_empty(), f)
            }
            value => {
                value.as_expression().is_some_and(|value| can_group_expression_argument(value, f))
            }
        };
        (can_group && !has_comment_around_last_argument(None, value.span(), f))
            .then_some(GroupedCallArgumentLayout::GroupedLastArgument)
    }

    fn as_lambda<'e>(argument: &'e Self) -> Option<&'e LambdaExpression<'a>> {
        argument.as_expression().and_then(<Expression as Argument>::as_lambda)
    }

    /// An annotation's values are constants, never calls.
    fn is_direct_call(_argument: &Self) -> bool {
        false
    }

    /// An array value always starts on the line of the `(`.
    fn prefers_own_line(_argument: &Self) -> bool {
        false
    }

    /// An annotation's element-value pairs are not arguments, and its single
    /// value is the only entry of its list.
    fn row_width(
        _arguments: &AstNode<'_, 'a, Vec<'a, Self>>,
        _f: &JavaFormatter<'_, 'a>,
    ) -> Option<usize> {
        None
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ElementValuePair<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        AssignmentLike::ElementValuePair(self).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ElementValueArrayInitializer<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let values = self.values();
        let numbers = can_concisely_print_array_list(
            self.span,
            self.values.iter().map(ElementValue::as_expression),
            f,
        );
        let rows = list_row_width(&self.values, f);
        FormatArrayInitializer::new(&values, numbers, rows).fmt(f);
    }
}
