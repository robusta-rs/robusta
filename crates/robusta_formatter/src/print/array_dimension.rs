use robusta_allocator::Vec;
use robusta_ast::{Annotation, ArrayCreation, ArrayDimension, ArrayTypeDimension, Type};
use robusta_formatter_core::{format_args, write};
use robusta_span::{GetSpan, Span};

use crate::ast_nodes::{AstNode, AstNodeListElement};
use crate::formatter::separated::format_delimited_frame;
use crate::formatter::{prelude::*, trivia::format_dangling_comments};
use crate::print::{
    FormatWrite, annotations::format_type_annotations, names::class_type_wraps_line,
};
use crate::utils::{
    format_node_without_trailing_comments::format_content_without_comments_after,
    statement_body::{
        comment_ends_line_before_opener, format_after_comments_before_opener_with_indent,
        format_on_wrapped_line,
    },
};

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ArrayCreation<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        write!(f, ["new", space()]);
        let element_end = self.element.span().end;
        let annotated = |dimension: &ArrayDimension<'_>| !dimension.annotations.is_empty();
        let wrapped = type_wraps_line(f, &self.element)
            || dimensions_wrap_line(f, element_end, &self.dims, annotated);
        format_content_without_comments_after(&self.element(), element_end, f);
        format_dimensions(f, element_end, &self.dims(), annotated, false);
        if let Some(init) = self.init() {
            format_on_wrapped_line(wrapped, &format_args!(space(), init), f);
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ArrayDimension<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let Some(length) = self.length() else {
            format_empty_dimension(f, &self.annotations(), self.span);
            return;
        };
        format_type_annotations(f, &self.annotations());
        format_delimited_frame(f, "[", "]", None, |f| length.fmt(f));
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ArrayTypeDimension<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_empty_dimension(f, &self.annotations(), self.span);
    }
}

/// A dimension's type-use annotations and its `[]`, which together span `span`.
fn format_empty_dimension<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    annotations: &AstNode<'_, 'a, Vec<'a, Annotation<'a>>>,
    span: Span,
) {
    format_type_annotations(f, annotations);
    let open_end = f.comments().position_after_character(
        annotations.last().map_or(span.start, |last| last.span.end),
        b'[',
    );
    write!(
        f,
        [
            "[",
            format_dangling_comments(Span::new(open_end, span.end)).with_soft_block_indent(),
            "]"
        ]
    );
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
    format_array_type_dimensions_with_indent(f, preceding_end, dimensions, false)
}

/// [`format_array_type_dimensions`], indenting a `[` that a comment wraps
/// twice when `double` is set, as in a method's return type.
pub fn format_array_type_dimensions_with_indent<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    preceding_end: u32,
    dimensions: &AstNode<'_, 'a, Vec<'a, ArrayTypeDimension<'a>>>,
    double: bool,
) -> u32 {
    let annotated = |dimension: &ArrayTypeDimension<'_>| !dimension.annotations.is_empty();
    format_dimensions(f, preceding_end, dimensions, annotated, double)
}

/// A dimension after the text ending at `preceding_end`, separated from it by
/// the comments before its `[`, or by a space before its first annotation,
/// where the leading pass of the node starting there prints them. A `[` that a
/// comment wraps is indented twice when `double` is set.
fn format_dimension_after<'a>(
    f: &mut JavaFormatter<'_, 'a>,
    preceding_end: u32,
    annotated: bool,
    double: bool,
    dimension: &impl Format<'a, JavaFormatContext<'a>>,
) {
    if annotated {
        space().fmt(f);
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
    dimensions_wrap_line(f, preceding_end, dimensions, |dimension| {
        !dimension.annotations.is_empty()
    })
}

/// Whether a comment that ends its line comes before the `[` of one of
/// `dimensions`, after the text ending at `preceding_end`, so the code after
/// them continues a wrapped line.
fn dimensions_wrap_line<D: GetSpan>(
    f: &JavaFormatter<'_, '_>,
    preceding_end: u32,
    dimensions: &[D],
    annotated: fn(&D) -> bool,
) -> bool {
    let mut preceding_end = preceding_end;
    dimensions.iter().any(|dimension| {
        let wraps = !annotated(dimension) && comment_ends_line_before_opener(preceding_end, f);
        preceding_end = dimension.span().end;
        wraps
    })
}

/// Whether a comment that ends its line comes before the `[` of one of `ty`'s
/// dimensions or the type arguments of one of its class names, so the code
/// after `ty` continues a wrapped line.
pub fn type_wraps_line(f: &JavaFormatter<'_, '_>, ty: &Type<'_>) -> bool {
    match ty {
        Type::Array(array) => {
            type_wraps_line(f, &array.element)
                || array_type_dimensions_wrap_line(f, array.element.span().end, &array.dims)
        }
        _ => ty.as_class_type().is_some_and(|ty| class_type_wraps_line(f, ty)),
    }
}

/// `dimensions` after the text ending at `preceding_end`, as
/// [`format_dimension_after`] prints each; returns where the last one ends.
fn format_dimensions<'a, D: AstNodeListElement>(
    f: &mut JavaFormatter<'_, 'a>,
    preceding_end: u32,
    dimensions: &AstNode<'_, 'a, Vec<'a, D>>,
    annotated: fn(&D) -> bool,
    double: bool,
) -> u32
where
    for<'p> AstNode<'p, 'a, D>: Format<'a, JavaFormatContext<'a>>,
{
    let mut preceding_end = preceding_end;
    for dimension in dimensions {
        let end = dimension.span().end;
        let content = format_with(|f| format_content_without_comments_after(&dimension, end, f));
        format_dimension_after(f, preceding_end, annotated(dimension.inner()), double, &content);
        preceding_end = end;
    }
    preceding_end
}
