use robusta_allocator::Vec;
use robusta_ast::{Annotation, ArrayCreation, ArrayDimension, ArrayTypeDimension, Type};
use robusta_formatter_core::{format_args, write};
use robusta_span::{GetSpan, Span};

use crate::ast_nodes::{AstNode, AstNodeListElement};
use crate::formatter::separated::format_delimited_frame;
use crate::formatter::{prelude::*, trivia::format_dangling_comments};
use crate::print::{
    FormatWrite,
    annotations::{annotations_wrap_line, format_inline_nodes},
    names::{class_type_wraps_line, is_header_type},
};
use crate::utils::{
    format_node_without_trailing_comments::format_content_without_comments_after,
    statement_body::{
        comment_ends_line_before_opener, format_after_comments_before_opener_with_indent,
        format_on_wrapped_line, format_on_wrapped_line_with_indent,
    },
};

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ArrayCreation<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        write!(f, ["new", space()]);
        let element_end = self.element.span().end;
        let type_wrapped = type_wraps_line(f, &self.element);
        let wrapped = type_wrapped || dimensions_wrap_line(f, element_end, &self.dims);
        format_content_without_comments_after(&self.element(), element_end, f);
        format_dimensions(f, element_end, &self.dims(), type_wrapped, false);
        if let Some(init) = self.init() {
            format_on_wrapped_line(wrapped, &format_args!(space(), init), f);
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ArrayDimension<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let Some(length) = self.length() else {
            format_empty_dimension(f, &self.annotations(), self.span, false);
            return;
        };
        let brackets =
            format_with(|f| format_delimited_frame(f, "[", "]", None, |f| length.fmt(f)));
        format_annotations_before_brackets(f, &self.annotations(), false, &brackets);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ArrayTypeDimension<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_empty_dimension(f, &self.annotations(), self.span, is_header_type(self.parent()));
    }
}

/// A dimension's type-use annotations and its `[]`, which together span `span`,
/// as [`format_annotations_before_brackets`] prints them.
fn format_empty_dimension<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    annotations: &AstNode<'_, 'a, Vec<'a, Annotation<'a>>>,
    span: Span,
    double: bool,
) {
    let open_end = f.comments().position_after_character(
        annotations.last().map_or(span.start, |last| last.span.end),
        b'[',
    );
    let brackets = format_with(|f| {
        write!(
            f,
            [
                "[",
                format_dangling_comments(Span::new(open_end, span.end)).with_soft_block_indent(),
                "]"
            ]
        );
    });
    format_annotations_before_brackets(f, annotations, double, &brackets);
}

/// A dimension's type-use `annotations`, then its `brackets`. The comments
/// between the last annotation and the `[` stay before the `[`, which a space
/// divides from them on their line. When one ends its line, they and the
/// brackets are indented as a wrapped line, twice when `double` is set, as in
/// a return type.
fn format_annotations_before_brackets<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    annotations: &AstNode<'_, 'a, Vec<'a, Annotation<'a>>>,
    double: bool,
    brackets: &impl Format<'a, JavaFormatContext<'a>>,
) {
    let Some(last) = annotations.iter().last() else {
        brackets.fmt(f);
        return;
    };
    format_inline_nodes(f, annotations.iter().take(annotations.len() - 1));
    let end = last.span.end;
    format_content_without_comments_after(&last, end, f);
    let spaced = !comment_ends_line_before_opener(end, f);
    let brackets = format_with(|f| write!(f, [maybe_space(spaced), brackets]));
    format_after_comments_before_opener_with_indent(end, b'[', &brackets, double, f);
}

/// An array type's dimensions (`int[]`), or those after a declarator's name
/// (`int a[]`) or a method's parameter list (`int f()[]`). `preceding_end` is
/// where the text before the first dimension ends; returns where the last one
/// ends.
pub fn format_array_type_dimensions<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    preceding_end: u32,
    dimensions: &AstNode<'_, 'a, Vec<'a, ArrayTypeDimension<'a>>>,
) -> u32 {
    format_array_type_dimensions_with_indent(f, preceding_end, dimensions, false, false)
}

/// [`format_array_type_dimensions`] after text that `wrapped` a line, as
/// [`format_dimensions`] takes them, indenting a wrapped line twice when
/// `double` is set, as in a method's return type.
pub fn format_array_type_dimensions_with_indent<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    preceding_end: u32,
    dimensions: &AstNode<'_, 'a, Vec<'a, ArrayTypeDimension<'a>>>,
    wrapped: bool,
    double: bool,
) -> u32 {
    format_dimensions(f, preceding_end, dimensions, wrapped, double)
}

/// A dimension after the text ending at `preceding_end`, separated from it by
/// the comments before its `[`, or by a space before its first annotation,
/// where the leading pass of the node starting there prints them. A `[` that a
/// comment wraps is indented twice when `double` is set. A line comment moved
/// behind that text ends its line before the first annotation, as if written
/// there.
fn format_dimension_after<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    preceding_end: u32,
    annotated: bool,
    double: bool,
    dimension: &impl Format<'a, JavaFormatContext<'a>>,
) {
    if annotated {
        if f.comments().moved_line_comment_at(preceding_end).is_some() {
            hard_line_break().fmt(f);
        } else {
            space().fmt(f);
        }
        dimension.fmt(f);
    } else {
        format_after_comments_before_opener_with_indent(preceding_end, b'[', dimension, double, f);
    }
}

/// [`dimensions_wrap_line`] for the dimensions [`format_array_type_dimensions`]
/// prints.
pub fn array_type_dimensions_wrap_line(
    f: &JavaFormatter<'_, '_>,
    preceding_end: u32,
    dimensions: &[ArrayTypeDimension<'_>],
) -> bool {
    dimensions_wrap_line(f, preceding_end, dimensions)
}

/// Whether a comment that ends its line comes before the `[` of one of
/// `dimensions`, after the text ending at `preceding_end`, or before the `(`
/// of one of their annotations, so the code after them continues a wrapped
/// line.
fn dimensions_wrap_line<'a>(
    f: &JavaFormatter<'_, '_>,
    preceding_end: u32,
    dimensions: &[impl Dimension<'a>],
) -> bool {
    let mut preceding_end = preceding_end;
    dimensions.iter().any(|dimension| {
        let wraps = dimension_wraps_line(f, preceding_end, dimension.annotations());
        preceding_end = dimension.span().end;
        wraps
    })
}

/// Whether a comment that ends its line comes before the `[` of a dimension,
/// after its last annotation or, with none, after the text ending at
/// `preceding_end`, or before the `(` of one of its `annotations`.
fn dimension_wraps_line(
    f: &JavaFormatter<'_, '_>,
    preceding_end: u32,
    annotations: &[Annotation<'_>],
) -> bool {
    let bracket_after = annotations.last().map_or(preceding_end, |last| last.span.end);
    annotations_wrap_line(f, annotations) || comment_ends_line_before_opener(bracket_after, f)
}

/// Whether a comment that ends its line comes before the `[` of one of `ty`'s
/// dimensions, the type arguments of one of its class names, or the `(` of
/// one of its annotations, so the code after `ty` continues a wrapped line.
pub fn type_wraps_line(f: &JavaFormatter<'_, '_>, ty: &Type<'_>) -> bool {
    match ty {
        Type::Primitive(primitive) => annotations_wrap_line(f, &primitive.annotations),
        Type::Array(array) => {
            type_wraps_line(f, &array.element)
                || array_type_dimensions_wrap_line(f, array.element.span().end, &array.dims)
        }
        _ => ty.as_class_type().is_some_and(|ty| class_type_wraps_line(f, ty)),
    }
}

/// A dimension of an array creation or an array type.
trait Dimension<'a>: GetSpan {
    /// The type-use annotations before its `[`.
    fn annotations(&self) -> &[Annotation<'a>];
}

impl<'a> Dimension<'a> for ArrayDimension<'a> {
    fn annotations(&self) -> &[Annotation<'a>] {
        &self.annotations
    }
}

impl<'a> Dimension<'a> for ArrayTypeDimension<'a> {
    fn annotations(&self) -> &[Annotation<'a>] {
        &self.annotations
    }
}

/// `dimensions` after the text ending at `preceding_end`, as
/// [`format_dimension_after`] prints each; returns where the last one ends.
/// Once that text has `wrapped` a line, or a dimension has, each dimension
/// after it continues the wrapped line, unless a comment wraps its own `[`
/// with no annotation before it.
fn format_dimensions<'a, D: AstNodeListElement + Dimension<'a>>(
    f: &mut JavaFormatter<'_, 'a>,
    preceding_end: u32,
    dimensions: &AstNode<'_, 'a, Vec<'a, D>>,
    wrapped: bool,
    double: bool,
) -> u32
where
    for<'p> AstNode<'p, 'a, D>: Format<'a, JavaFormatContext<'a>>,
{
    let mut preceding_end = preceding_end;
    let mut wrapped = wrapped;
    for dimension in dimensions {
        let end = dimension.span().end;
        let content = format_with(|f| format_content_without_comments_after(&dimension, end, f));
        let annotations = dimension.inner().annotations();
        let annotated = !annotations.is_empty();
        let wraps = dimension_wraps_line(f, preceding_end, annotations);
        let dimension = format_with(|f| {
            format_dimension_after(f, preceding_end, annotated, double, &content);
        });
        let continues = wrapped && (annotated || !wraps);
        format_on_wrapped_line_with_indent(continues, double, &dimension, f);
        wrapped |= wraps;
        preceding_end = end;
    }
    preceding_end
}
