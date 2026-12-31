pub mod annotations;
pub mod array_dimension;
pub mod array_element_list;
pub mod array_initializer;
mod assert_statement;
pub mod binary_like_expression;
pub mod block_statement;
pub mod call_like_expression;
mod cast_expression;
pub mod class;
pub mod import_declaration;
pub mod intersection_type;
pub mod lambda_expression;
pub mod member_expression;
pub mod method;
mod method_reference;
pub mod module_declaration;
pub mod names;
pub mod parameters;
pub mod pattern;
pub mod program;
pub mod return_or_throw_statement;
pub mod semicolon;
mod statement_expression_list;
pub mod switch_statement;
pub mod text_block;
pub mod try_statement;
pub mod type_parameters;
mod union_type;
pub mod variable_declaration;

use crate::formatter::comments::stays_on_operator_line;
use crate::formatter::prelude::*;
use crate::formatter::separated::{argument_list_end, format_after_opening_paren_comment};
use crate::formatter::trivia::{
    FormatLeadingComments, FormatTrailingComments, comments_before_break,
    format_opening_bracket_comment, format_trailing_comments,
};
use crate::print::annotations::{
    annotations_measure_name, format_modifiers_grouped, format_type_annotations,
};
use crate::print::array_dimension::{
    format_array_type_dimensions, format_array_type_dimensions_with_indent, type_wraps_line,
};
use crate::print::binary_like_expression::BinaryLikeExpression;
use crate::print::call_like_expression::arguments::format_arguments;
use crate::print::member_expression::{Member, MemberLayout, format_member_after_object};
use crate::print::names::is_header_type;
use crate::print::return_or_throw_statement::format_keyword_expression_statement;
use crate::print::semicolon::FormatContentWithSemicolon;
use crate::print::text_block::{format_text_block, wrapped_text_block_start};
use crate::print::type_parameters::format_type_arguments_before_name;

use crate::ast_nodes::impls::ast_nodes::format_node_leading_comments;
use crate::ast_nodes::{AstNode, AstNodes};
use crate::utils::assignment_like::{
    AssignmentLike, AssignmentLikeLayout, set_starting_chain_layout, starts_next_line,
};
use crate::utils::braced_body::format_head_body;
use crate::utils::conditional::should_extra_indent;
use crate::utils::expression::{
    end_before_postfix_comment, has_comment_around, moved_postfix_comments,
};
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::member_chain::{
    ClosingBrackets, closes_on_own_line, innermost_cast_or_assignment,
};
use crate::utils::statement_body::{
    FormatStatementBody, StatementContinuation, comment_ends_line_before_opener,
    format_continuation_keyword, write_comments_after_unbraced_body,
    write_comments_before_call_opener, write_comments_before_opener, write_comments_between_blocks,
    write_node_with_terminator, write_trailing_comments, write_trailing_comments_before,
};
use crate::utils::{is_header_condition, keyword_end};
use robusta_allocator::Vec;
use robusta_ast::*;
use robusta_formatter_core::{
    FormatElement, FormatElements, GroupId, GroupMode, Tag, format_args, text_width, write,
};
use robusta_span::{GetSpan, Span};
use robusta_syntax::operator::UnaryOp;
use robusta_syntax::unicode_escape::SourceBytes;
use std::cell::Cell;

pub trait FormatWrite<'a> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>);

    fn leading_comments_start(&self) -> u32
    where
        Self: GetSpan,
    {
        self.span().start
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, IntLiteral<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        text_without_whitespace(self.raw).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, FloatLiteral<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        text_without_whitespace(self.raw).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, CharLiteral<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        text(self.raw).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, StringLiteral<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        if self.is_text_block() {
            format_text_block(self, f);
        } else {
            text(self.raw).fmt(f);
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, BooleanLiteral> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        // The source spelling keeps any Unicode escapes.
        text_without_whitespace(f.source_text().slice_range(self.span.start, self.span.end)).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, NullLiteral> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        // The source spelling keeps any Unicode escapes.
        text_without_whitespace(f.source_text().slice_range(self.span.start, self.span.end)).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ThisExpression> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        "this".fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, Super> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        "super".fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, QualifiedThis<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let in_header = is_header_condition(self.parent(), self.span);
        format_qualified_keyword(f, &self.qualifier(), "this", in_header);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, QualifiedSuper<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let in_header = is_header_condition(self.parent(), self.span);
        format_qualified_keyword(f, &self.qualifier(), "super", in_header);
    }
}

/// `Outer.this` or `Outer.super`.
pub fn format_qualified_keyword<'p, 'a, T: GetSpan>(
    f: &mut JavaFormatter<'_, 'a>,
    qualifier: &AstNode<'p, 'a, T>,
    keyword: &'static str,
    in_header: bool,
) where
    AstNode<'p, 'a, T>: Format<'a, JavaFormatContext<'a>>,
{
    let span = qualifier.span();
    format_content_without_comments_after(qualifier, span.end, f);
    format_dot_before_nodeless_operand(span, &keyword, in_header, f);
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ClassLiteral<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let ty = self.ty.span();
        format_content_without_comments_after(&self.ty(), ty.end, f);
        let in_header = is_header_condition(self.parent(), self.span);
        format_dot_before_nodeless_operand(ty, &"class", in_header, f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, UnaryExpression<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        self.op.as_str().fmt(f);
        // `- -x` must keep its space: fused to `--x` it would tokenize as
        // a decrement and change meaning (same for `+ +x`, `- --x`, and
        // `+ ++x`).
        let inner_op = match &self.operand {
            Expression::Unary(inner) => inner.op.as_str(),
            Expression::Update(inner) if inner.prefix => inner.op.as_str(),
            _ => "",
        };
        let would_fuse = matches!(self.op, UnaryOp::Plus | UnaryOp::Minus)
            && inner_op.starts_with(self.op.as_str());
        format_prefix_operand(&self.as_ast_nodes(), &self.operand(), would_fuse, f);
    }
}

/// Writes the operand after a prefix operator, separated by a space when
/// `spaced`. A comment ending the operator's line keeps it, and the operand is
/// indented below it as a wrapped line.
fn format_prefix_operand<'a>(
    operator: &AstNodes<'_, 'a>,
    operand: &(impl Format<'a, JavaFormatContext<'a>> + GetSpan),
    spaced: bool,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let (glued, layout) = comments_after_prefix_operator(operand.span().start, false, f);
    if matches!(layout, OperandLayout::HardBreak) {
        FormatTrailingComments::Comments(glued).fmt(f);
        let in_header = is_header_condition(operator.parent(), operator.span());
        wrapped_indent(in_header, &format_args!(hard_line_break(), operand)).fmt(f);
        return;
    }
    if spaced {
        space().fmt(f);
    }
    FormatLeadingComments::Inline(glued).fmt(f);
    operand.fmt(f);
}

/// Where the operand of a prefix operator starts after the comments between
/// them.
pub enum OperandLayout {
    Inline,
    SoftBreak,
    HardBreak,
}

/// Splits the comments after a prefix operator, such as `!` or a cast's `)`,
/// into those that stay on its line and those that lead the operand, and
/// chooses the operand's layout. `has_deferred_comment` says a comment before
/// the cast's `)` prints after it.
pub fn comments_after_prefix_operator<'a>(
    operand_start: u32,
    has_deferred_comment: bool,
    f: &JavaFormatter<'_, 'a>,
) -> (&'a [Comment], OperandLayout) {
    let comments = f.comments();
    let pending = comments.comments_before(operand_start);
    let glued_count = if has_deferred_comment {
        0
    } else {
        let stays = pending.iter().take_while(|comment| stays_on_operator_line(comment)).count();
        if stays == pending.len() {
            stays
        } else {
            pending[..stays]
                .iter()
                .rposition(|comment| !comment.is_multiline_block())
                .map_or(0, |last| last + 1)
        }
    };
    let (glued, leading) = pending.split_at(glued_count);
    let starts_after_break = glued.iter().any(Comment::is_line)
        || leading.iter().any(|comment| {
            comment.is_line()
                || comment.followed_by_newline()
                    && (comment.preceded_by_newline() || comment.is_multiline_block())
        })
        || has_deferred_comment && leading.iter().skip(1).any(Comment::preceded_by_newline)
        || !has_deferred_comment
            && leading.first().is_some_and(Comment::preceded_by_newline)
            && leading.iter().any(Comment::followed_by_newline);
    let layout = if starts_after_break {
        OperandLayout::HardBreak
    } else if has_deferred_comment
        && leading.last().is_some_and(|comment| {
            f.source_text().lines_after_skipping_terminators(comment.span.end, Some(operand_start))
                > 0
        })
    {
        // Break before a moved block run whenever its end also breaks.
        OperandLayout::SoftBreak
    } else {
        OperandLayout::Inline
    };
    (glued, layout)
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, UpdateExpression<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let target = self.target();
        if self.prefix {
            self.op.as_str().fmt(f);
            format_prefix_operand(&self.as_ast_nodes(), &target, false, f);
            return;
        }
        let target_end = target.span().end;
        let in_place =
            matches!(self.parent(), AstNodes::ExpressionStatement(_) | AstNodes::SwitchRule(_))
                && f.comments().has_comment_in_span(Span::new(target_end, self.span.end))
                || postfix_operator_keeps_line(self.inner(), f);
        let moved = moved_postfix_comments(target_end, self.span.end, f).next();
        if in_place {
            format_content_without_comments_after(&target, target_end, f);
            let comments = f.comments().comments_before(self.span.end);
            write_comments_between_blocks(comments, f);
        } else if let Some(moved) = moved {
            format_content_without_comments_after(&target, moved.span.start, f);
        } else {
            target.fmt(f);
        }
        self.op.as_str().fmt(f);
        if !in_place && moved.is_some() {
            format_comments_behind_postfix_operator(self.span.end, f);
        }
    }
}

/// Defers the comments moved behind a postfix operator to the outermost
/// expression ending there. Own-line comments lead what follows the operator.
fn format_comments_behind_postfix_operator(end: u32, f: &mut JavaFormatter<'_, '_>) {
    let comments = f.comments().comments_before(end);
    if let Some(comment) = comments.iter().rfind(|comment| comment.is_line()).or(comments.first()) {
        let pending = &f.comments().unprinted_comments()[comments.len()..];
        let line_end = separator_after_postfix_operator(end, f)
            .filter(|_| f.source_text().comments_on_line_after(pending, end).is_empty())
            .unwrap_or(end);
        f.context_mut().comments_mut().mark_comment_pending_behind(end, line_end, comment);
    }
}

/// Whether a postfix operator keeps its line after a line comment between it
/// and its operand. Moved in front of that comment, it would bring another
/// line comment onto that line: one trailing the operator, or one trailing the
/// `;` or `,` after it, which moves with it.
pub fn postfix_operator_keeps_line(
    update: &UpdateExpression<'_>,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    let comments = f.comments();
    if update.prefix
        || !comments
            .all_comments_in_range(update.target.span().end, update.span.end)
            .any(Comment::is_line)
    {
        return false;
    }
    let ends_with_line_comment =
        |end| comments.comments_trailing_on_line_after(end).last().is_some_and(Comment::is_line);
    ends_with_line_comment(update.span.end)
        || separator_after_postfix_operator(update.span.end, f).is_some_and(ends_with_line_comment)
}

/// The end of the `;` or `,` after the postfix operator ending at `end`, which
/// moves with the operator unless a comment that starts or ends a line
/// separates them.
fn separator_after_postfix_operator(end: u32, f: &JavaFormatter<'_, '_>) -> Option<u32> {
    let comments = f.comments();
    let next = comments.token_start_after(end);
    let is_separator = |byte| matches!(byte, b';' | b',');
    SourceBytes::new(&f.source_text().as_str()[next as usize..])
        .next_with_escapes(is_separator)
        .filter(|&(byte, _)| is_separator(byte))
        .filter(|_| {
            !comments
                .all_comments_in_range(end, next)
                .any(|comment| comment.preceded_by_newline() || comment.followed_by_newline())
        })
        .map(|(_, length)| next + u32::try_from(length).unwrap())
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, BinaryExpression<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        BinaryLikeExpression::Binary(self).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, InstanceofExpression<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        BinaryLikeExpression::Instanceof(self).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, AssignmentExpression<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        AssignmentLike::AssignmentExpression(self).fmt(f);
    }
}

/// The `.` after `qualifier`, then `operand`, which starts with a token the
/// AST keeps no node for: `Outer.this`, `String.class`, `outer.new Inner()`.
pub fn format_dot_before_nodeless_operand<'a>(
    qualifier: Span,
    operand: &impl Format<'a, JavaFormatContext<'a>>,
    in_header: bool,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let start = nodeless_operand_start(qualifier, f);
    let member = Member { separator: ".", start, layout: MemberLayout::Attached, in_header };
    format_member_after_object(qualifier, member, operand, f);
}

/// Where the operand after `qualifier` and its `.` starts.
pub fn nodeless_operand_start(qualifier: Span, f: &JavaFormatter<'_, '_>) -> u32 {
    f.comments().token_start_after(f.comments().position_after_character(qualifier.end, b'.'))
}

/// The suffix stays outside the separator's group so a hard break within
/// the suffix does not also force a break before it.
fn format_indented_continuation<'a>(
    separator: Line,
    suffix: &impl Format<'a, JavaFormatContext<'a>>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    format_indented_continuation_with_mode(separator, suffix, GroupMode::Flat, f);
}

fn format_indented_continuation_with_mode<'a>(
    separator: Line,
    suffix: &impl Format<'a, JavaFormatContext<'a>>,
    mode: GroupMode,
    f: &mut JavaFormatter<'_, 'a>,
) {
    format_wrapped_continuation(separator, suffix, mode, false, f);
}

/// [`format_indented_continuation_with_mode`], indenting a broken suffix twice
/// when `double` is set.
fn format_wrapped_continuation<'a>(
    separator: Line,
    suffix: &impl Format<'a, JavaFormatContext<'a>>,
    mode: GroupMode,
    double: bool,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let id = f.state().group_id("indented_continuation");
    let indented_separator = wrapped_indent(double, &separator);
    let separator = group(&indented_separator).with_mode(mode);
    group_then_indent(separator, suffix, id).double(double).fmt(f);
}

/// Where a declared name moves to an indented line below its type.
#[derive(Clone, Copy)]
enum NameBreak {
    /// Where the name does not fit after the type, up to the next break.
    IfNotFits,
    /// Where the name does not fit after the type, with the rest of the line
    /// measured flat, as [`format_wrapped_continuation`] measures it.
    IfNotFitsFlat,
    /// Where the name does not fit after the type, measured as
    /// [`IfNotFits`](Self::IfNotFits) measures it, while the groups before it
    /// measure it flat: a [first fallback](GroupMode::FirstFallback).
    IfNotFitsFirstFallback,
    /// Nowhere, after a type that [keeps the name](short_width_keeps_name).
    Never,
}

impl NameBreak {
    /// [`Never`](Self::Never) after a type that `keeps` the name, otherwise
    /// where the name does not fit, `measure_flat` or not.
    fn new(keeps: bool, measure_flat: bool) -> Self {
        if keeps {
            Self::Never
        } else if measure_flat {
            Self::IfNotFitsFlat
        } else {
            Self::IfNotFits
        }
    }

    /// The mode of the group whose break moves the name, or none where the
    /// name never moves.
    const fn group_mode(self) -> Option<GroupMode> {
        match self {
            Self::IfNotFits => Some(GroupMode::Flat),
            Self::IfNotFitsFlat => Some(GroupMode::MeasureFlat),
            Self::IfNotFitsFirstFallback => Some(GroupMode::FirstFallback),
            Self::Never => None,
        }
    }

    /// The line break a comment forces where the name would move. The groups
    /// that measure the name's break flat measure past this one too, so they
    /// break as without the comment.
    const fn forced_line(self) -> Line {
        match self {
            Self::IfNotFitsFlat | Self::IfNotFitsFirstFallback => hard_line_break().measure_flat(),
            Self::IfNotFits | Self::Never => hard_line_break(),
        }
    }
}

/// A declared name after its type, moved to an indented line as `name_break`
/// says. `name` is the name and the rest of its line, such as a declarator's
/// `= value`. Comments before the name lead it.
fn format_name_after_type<'a>(
    name_start: u32,
    name: &impl Format<'a, JavaFormatContext<'a>>,
    name_break: NameBreak,
    f: &mut JavaFormatter<'_, 'a>,
) {
    format_name_after_type_with_indent(name_start, name, name_break, false, f);
}

/// [`format_name_after_type`], indenting a moved name twice when `double` is
/// set, so a method name does not line up with the body below it.
fn format_name_after_type_with_indent<'a>(
    name_start: u32,
    name: &impl Format<'a, JavaFormatContext<'a>>,
    name_break: NameBreak,
    double: bool,
    f: &mut JavaFormatter<'_, 'a>,
) {
    if comments_move_name(f.comments().comments_before(name_start)) {
        format_separated_name(name_start, name, name_break, double, f);
        return;
    }
    let Some(mode) = name_break.group_mode() else {
        return write!(f, [space(), name]);
    };
    format_wrapped_continuation(soft_line_break_or_space(), name, mode, double, f);
}

/// `ty` before a declared name that moves as `name_break` says. A type that
/// keeps the name prints whole, as with an unlimited width, since a break
/// inside it would leave a short line too. Before a name measured flat, the
/// type is measured flat too, so the line is measured to the name.
fn format_type_before_name<'a>(
    ty: &impl Format<'a, JavaFormatContext<'a>>,
    name_break: NameBreak,
    f: &mut JavaFormatter<'_, 'a>,
) {
    match name_break {
        NameBreak::Never => f.remove_soft_lines(|f| ty.fmt(f)),
        NameBreak::IfNotFitsFlat => group(ty).measure_flat().fmt(f),
        NameBreak::IfNotFits | NameBreak::IfNotFitsFirstFallback => ty.fmt(f),
    }
}

/// Whether `ty`, starting its line, [keeps the name](short_width_keeps_name)
/// after it there. An annotated type is not a short name.
fn short_type_keeps_name(
    ty: &Type<'_>,
    name_start: u32,
    double: bool,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    type_width(ty, name_indent(double, f), f)
        .is_some_and(|width| short_width_keeps_name(width, ty.span().start, name_start, double, f))
}

/// The width of `ty` printed on one line, or none where that is more than
/// `limit` or the type holds an annotation. A nested type is measured against
/// what is left of `limit`, so the depth measured stays within it too.
fn type_width(ty: &Type<'_>, limit: usize, f: &JavaFormatter<'_, '_>) -> Option<usize> {
    let width = match ty {
        Type::Primitive(ty) => ty.annotations.is_empty().then(|| ty.kind.as_str().len()),
        Type::Array(array) => {
            if array.dims.iter().any(|dim| !dim.annotations.is_empty()) {
                return None;
            }
            let dims = "[]".len() * array.dims.len();
            Some(type_width(&array.element, limit.checked_sub(dims)?, f)? + dims)
        }
        it @ match_class_type!(Type) => class_type_width(it.to_class_type(), limit, f),
    };
    width.filter(|&width| width <= limit)
}

fn class_type_width(ty: &ClassType<'_>, limit: usize, f: &JavaFormatter<'_, '_>) -> Option<usize> {
    ty.self_and_qualifiers().try_fold(0, |width, ty| {
        let (annotations, name, args) = match ty {
            ClassType::Simple(ty) => (&ty.annotations, ty.name.span, &ty.args),
            ClassType::Qualified(ty) => (&ty.annotations, ty.name.span, &ty.args),
        };
        if !annotations.is_empty() {
            return None;
        }
        // A name prints its source spelling.
        let name = f.source_text().slice_range(name.start, name.end);
        let name = usize::try_from(text_width(name, f.options().indent_width)).ok()?;
        let dot = if width == 0 { 0 } else { ".".len() };
        let width = width + dot + name;
        let rest = limit.checked_sub(width)?;
        match args {
            Some(args) => Some(width + type_arguments_width(args, rest, f)?),
            None => Some(width),
        }
    })
}

fn type_arguments_width(
    args: &TypeArguments<'_>,
    limit: usize,
    f: &JavaFormatter<'_, '_>,
) -> Option<usize> {
    let separators = ", ".len() * args.args.len().saturating_sub(1);
    args.args.iter().try_fold("<>".len() + separators, |width, arg| {
        let rest = limit.checked_sub(width)?;
        let arg = match arg {
            TypeArgument::Wildcard(wildcard) if wildcard.annotations.is_empty() => {
                match &wildcard.bound {
                    Some(bound) => {
                        let keyword = "? ".len() + bound.kind.as_str().len() + " ".len();
                        keyword + type_width(&bound.ty, rest.checked_sub(keyword)?, f)?
                    }
                    None => "?".len(),
                }
            }
            TypeArgument::Wildcard(_) => return None,
            it => type_width(it.as_type()?, rest, f)?,
        };
        Some(width + arg).filter(|&width| width <= limit)
    })
}

/// How far a name moved below its type is indented past it: twice the
/// indent when `double` is set.
fn name_indent(double: bool, f: &JavaFormatter<'_, '_>) -> usize {
    usize::from(f.options().indent_width.value()) << usize::from(double)
}

/// Whether a type `width` wide, such as `void`, keeps the name after it on its
/// line. No wider than the name's indent past it, the type alone would be a
/// short line, so it stays even where the joined line does not fit. A comment
/// between them moves the name as after any type.
fn short_width_keeps_name(
    width: usize,
    type_start: u32,
    name_start: u32,
    double: bool,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    width <= name_indent(double, f)
        && !f.comments().has_any_comment_in_range(type_start, name_start)
}

/// Whether one of the comments before a name ends a line, which moves the name
/// to a line of its own. A comment spanning lines leaves the name after it on
/// its last line.
fn comments_move_name<'c>(comments: impl IntoIterator<Item = &'c Comment>) -> bool {
    comments.into_iter().any(Comment::followed_by_newline)
}

/// The break between a type and the name after it, then `name`, indented as
/// [`wrapped_indent`] indents them. Comments that end the type's line keep
/// their place, with the line break after them, while that line fits. When it
/// does not, those with a block comment among them move past the break, before
/// the name, as after an assignment's operator. Otherwise the name moves as
/// `name_break` says. Returns the group whose break moves the name, or none
/// where a comment before the name moves it or it never moves.
fn format_separated_name<'a>(
    name_start: u32,
    name: &impl Format<'a, JavaFormatContext<'a>>,
    name_break: NameBreak,
    double: bool,
    f: &mut JavaFormatter<'_, 'a>,
) -> Option<GroupId> {
    let Some(mode) = name_break.group_mode() else {
        write!(f, [space(), wrapped_indent(double, name)]);
        return None;
    };
    let comments = f.comments();
    let first = comments.comments_before(name_start).first();
    let line_end = match first {
        Some(first) if !first.preceded_by_newline() => {
            comments.end_of_line_comments_after(first.span.start)
        }
        _ => &[],
    };
    if line_end.iter().any(Comment::is_block) {
        let id = f.state().group_id("type_line_comments");
        // After a line comment, the name starts the next line either way.
        let ends_with_line_comment = line_end.last().is_some_and(Comment::is_line);
        let name = name.memoized();
        let after_break = format_once(|f| {
            if ends_with_line_comment {
                hard_line_break().fmt(f);
            } else {
                space().fmt(f);
            }
            name.fmt(f);
        });
        let after = format_once(|f| {
            let separator = format_with(|f| {
                if ends_with_line_comment {
                    hard_line_break().fmt(f);
                } else {
                    soft_line_break_or_space().fmt(f);
                }
            });
            wrapped_indent(double, &format_args!(separator, name)).fmt(f);
        });
        let comments = FormatTrailingComments::Comments(line_end);
        comments_before_break(id, double, &comments, &after_break, &after).fmt(f);
        return None;
    }
    if !line_end.is_empty() {
        // A line comment does not count toward the width of the type's line.
        FormatTrailingComments::Comments(line_end).fmt(f);
        wrapped_indent(double, &format_args!(name_break.forced_line(), name)).fmt(f);
        return None;
    }
    let mut name_group = None;
    let separator = format_once(|f| {
        // A space before the comment's hard break would only affect fitting.
        if !f.comments().lead_on_own_line(name_start) {
            let id = f.state().group_id("separated_name");
            let line = soft_line_break_or_space();
            group(&line).with_group_id(Some(id)).with_mode(mode).fmt(f);
            name_group = Some(id);
        }
    });
    wrapped_indent(double, &format_args!(separator, name)).fmt(f);
    name_group
}

/// The modifiers and type of a declaration whose type never [keeps the
/// name](short_width_keeps_name). Returns where the name after them moves,
/// measured flat after [grouped annotations](annotations_measure_name).
fn format_modifiers_and_type<'a>(
    modifiers: &AstNode<'_, 'a, Vec<'a, Modifier<'a>>>,
    ty: &(impl Format<'a, JavaFormatContext<'a>> + GetSpan),
    f: &mut JavaFormatter<'_, 'a>,
) -> NameBreak {
    format_modifiers_grouped(f, modifiers);
    let name_break = NameBreak::new(false, annotations_measure_name(modifiers, false));
    let ty = format_with(|f| format_content_without_comments_after(ty, ty.span().end, f));
    format_type_before_name(&ty, name_break, f);
    name_break
}

/// [`format_modifiers_and_type`] for a catch parameter or an enhanced `for`
/// variable, on wrapped lines of the header's parentheses.
fn format_header_variable_type<'a>(
    modifiers: &AstNode<'_, 'a, Vec<'a, Modifier<'a>>>,
    ty: &(impl Format<'a, JavaFormatContext<'a>> + GetSpan),
    f: &mut JavaFormatter<'_, 'a>,
) -> NameBreak {
    let mut name_break = NameBreak::IfNotFits;
    let content = format_once(|f| name_break = format_modifiers_and_type(modifiers, ty, f));
    wrapped_indent(true, &content).fmt(f);
    name_break
}

// Adapted from https://github.com/oxc-project/oxc/blob/676b7e19e5216d51efe4b12a1bacf7a9aaf2164d/crates/oxc_formatter/src/print/mod.rs
/// An expression whose enclosing parentheses bound its leading and trailing comments.
///
/// Deliberately ungrouped: the expression owns its breaks, and the parentheses
/// stay attached to its first and last tokens. A group around the parentheses
/// would expand on multiline content and introduce an unwanted delimiter break.
/// Without a group's closing break to flush trailing line comments, the closing
/// delimiter needs a line-suffix boundary so those comments stay inside it.
///
/// A cast, binary, or `instanceof` expression that is a member's object
/// breaks inside the parentheses instead, with its comments, as does a binary
/// or `instanceof` expression that is a prefix operator's operand, a
/// conditional where [`should_extra_indent`] holds, and a binary,
/// `instanceof`, or conditional expression that is a conditional's test, and
/// any expression after a line comment on the `(`'s line. With `text_blocks`,
/// a text block right after `(` also breaks inside. Apart from a cast, these
/// keep the layout of a header's condition.
impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ParenthesizedExpression<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        "(".fmt(f);
        let expression = self.expression();
        let expression_start = self.expression.span().start;
        if format_after_opening_paren_comment(f, expression_start, &expression).is_some() {
            ")".fmt(f);
        } else if self.breaks_inside(f) {
            write!(f, [group(&soft_block_indent(&expression)), ")"]);
        } else {
            expression.fmt(f);
            let end = expression.span().end;
            let comments = f.comments();
            // A block comment after the postfix operator takes a new line
            // when the moved block comment has already taken its own.
            if comments.moved_comment_at(end).is_some_and(|comment| comment.is_block())
                && comments.printed_comments().last().is_some_and(|comment| {
                    comment.span.start >= end && comment.span.end < self.span.end
                })
            {
                hard_line_break().fmt(f);
            }
            write!(f, [line_suffix_boundary(), ")"]);
        }
    }
}

impl<'a> AstNode<'_, 'a, ParenthesizedExpression<'a>> {
    /// Whether the expression breaks inside the parentheses, which then start
    /// and end lines of their own.
    pub fn breaks_inside(&self, f: &JavaFormatter<'_, '_>) -> bool {
        if wrapped_text_block_start(&self.expression, f) == Some(self.expression.span().start) {
            return true;
        }
        let parent = self.parent();
        let is_member_object = parent.is_member_object_span(self.span);
        match self.expression {
            Expression::Cast(_) => is_member_object,
            Expression::Binary(_) | Expression::Instanceof(_) => {
                ((is_member_object || self.as_ast_nodes().is_parenthesized_unary_operand())
                    && !is_header_condition(parent, self.span))
                    || self.as_ast_nodes().is_parenthesized_conditional_test()
            }
            Expression::Conditional(_) => {
                (is_member_object
                    && !is_header_condition(parent, self.span)
                    && should_extra_indent(parent, self.span))
                    || self.as_ast_nodes().is_parenthesized_conditional_test()
            }
            _ => false,
        }
    }

    /// The expression where the parentheses stay attached to its first and
    /// last tokens, with no comment between, so its closing brackets and the
    /// `)` share a line.
    pub fn hugged_expression(
        &self,
        f: &JavaFormatter<'_, '_>,
    ) -> Option<AstNode<'_, 'a, Expression<'a>>> {
        let hugs =
            !self.breaks_inside(f) && !has_comment_around(self.span, self.expression.span(), f);
        hugs.then(|| self.expression())
    }

    /// Whether the `)` starts its line, after nothing but closing brackets,
    /// whenever the expression breaks: it breaks inside the parentheses, ends
    /// a conditional that is a member's object, which breaks before the `)` as
    /// well, or follows the closing brackets of the expression it hugs.
    pub fn closes_on_own_line(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        self.breaks_inside(f)
            || (matches!(self.expression, Expression::Conditional(_))
                && self.as_ast_nodes().is_parenthesized_member_object()
                && !is_header_condition(self.parent(), self.span))
            || self
                .hugged_expression(f)
                .is_some_and(|expression| closes_on_own_line(&expression, f))
    }
}

/// A header's `(condition)` from `header_start`.
///
/// A condition that can break keeps the parentheses on its first and last
/// tokens. One that cannot breaks inside them instead, as does one after a
/// line comment on the `(`'s line. With `text_blocks`, a text block right
/// after the opening parenthesis starts a wrapped line.
///
/// Returns the id of a group when the `)` starts its line after nothing but
/// closing brackets wherever that group breaks: the one around the condition or
/// the last operand of a binary condition, or the one a comment breaks.
pub fn format_header_condition<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    header_start: u32,
    condition: &AstNode<'_, 'ast, Expression<'ast>>,
) -> Option<GroupId> {
    let condition_span = condition.span();
    let close_end = f.comments().position_after_character(condition_span.end, b')');
    let trailing = format_trailing_comments(Span::new(header_start, close_end), condition_span, 0);
    "(".fmt(f);
    let after_comment = format_once(|f| {
        format_node_leading_comments(condition.parent(), condition_span.start, f);
        format_content_without_comments_after(condition, condition_span.end, f);
        trailing.fmt(f);
    });
    if let Some(id) = format_after_opening_paren_comment(f, condition_span.start, &after_comment) {
        ")".fmt(f);
        return Some(id);
    }
    let has_trailing_comment = f.comments().has_any_comment_in_range(condition_span.end, close_end);
    let HeaderExpression { leading, formatted, mut id, mut closing_brackets } =
        HeaderExpression::new(condition, condition_span.end, has_trailing_comment, f);
    let can_break = may_break(&formatted);
    let breaks_before =
        wrapped_text_block_start(condition.inner(), f) == Some(condition_span.start);
    if !can_break && closing_brackets.is_none() {
        id = Some(f.state().group_id("header_condition"));
        closing_brackets = id;
    }
    let leading = format_once(|f| f.write_elements(leading));
    let formatted = format_once(|f| f.write_elements(formatted));
    if can_break || breaks_before {
        // Only the condition's own breaks, not a leading comment's, put its
        // closing brackets on their line.
        let content = group(&formatted).with_group_id(id);
        leading.fmt(f);
        if breaks_before {
            wrapped_indent(true, &format_args!(hard_line_break(), content)).fmt(f);
        } else {
            content.fmt(f);
        }
        trailing.fmt(f);
        format_header_close(condition_span.end, f).or(closing_brackets)
    } else {
        let content = format_once(|f| write!(f, [leading, formatted, trailing]));
        write!(f, [group(&soft_block_indent(&content)).with_group_id(id), ")"]);
        closing_brackets
    }
}

/// The `)` that ends a header after the expression ending at `end` and the
/// comments between them.
///
/// Returns the id of a group that breaks when one of the comments ends its
/// line, so the `)` starts the next.
fn format_header_close(end: u32, f: &mut JavaFormatter<'_, '_>) -> Option<GroupId> {
    let id = comment_ends_line_before_opener(end, f).then(|| f.state().group_id("header_close"));
    if id.is_some() {
        group(&line_suffix_boundary()).with_group_id(id).should_expand(true).fmt(f);
    } else {
        line_suffix_boundary().fmt(f);
    }
    ")".fmt(f);
    id
}

/// The expression before a header's `)`, formatted, and what tells the body
/// after the header where the `)` starts its line after nothing but closing
/// brackets.
struct HeaderExpression<'a> {
    /// The comments before the expression, formatted apart, so their breaks do
    /// not count as the expression's.
    leading: Vec<'a, FormatElement<'a>>,
    /// The expression without the comments before it.
    formatted: Vec<'a, FormatElement<'a>>,
    /// The id for the group around `formatted`, where that group is
    /// `closing_brackets`.
    id: Option<GroupId>,
    /// The group that breaks where the `)` starts its line after nothing but
    /// closing brackets: the one around the expression, around a cast's
    /// operand or an assignment's value, or around the last operand of a binary
    /// expression.
    closing_brackets: Option<GroupId>,
}

impl<'a> HeaderExpression<'a> {
    /// Formats `expression` up to `end`. `has_trailing_comment` tells whether
    /// a comment comes between it and the `)`.
    fn new(
        expression: &AstNode<'_, 'a, Expression<'a>>,
        end: u32,
        has_trailing_comment: bool,
        f: &mut JavaFormatter<'_, 'a>,
    ) -> Self {
        let last_operand = (!has_trailing_comment)
            .then(|| last_operand_that_closes_on_own_line(expression, f))
            .flatten()
            .map(|span| (span, f.state().group_id("header_expression_operand")));
        let enclosing = f.context_mut().replace_last_condition_operand(last_operand);
        // The closing brackets of a cast or an assignment start their line only
        // where its operand or its value breaks, so it groups that code with the
        // header's group.
        let closes = !has_trailing_comment && closes_on_own_line(expression, f);
        let owner = closes.then(|| innermost_cast_or_assignment(expression.inner())).flatten().map(
            |owner| (owner.span(), ClosingBrackets::new(f.state().group_id("header_expression"))),
        );
        let enclosing_owner = f.context_mut().replace_closing_brackets_group(owner);
        let leading = f.format_to_vec(|f| {
            format_node_leading_comments(expression.parent(), expression.span().start, f);
        });
        let formatted =
            f.format_to_vec(|f| format_content_without_comments_after(expression, end, f));
        // An operand that did not take the group leaves no brackets to follow.
        let untaken = f.context_mut().replace_last_condition_operand(enclosing);
        let last_operand = last_operand.filter(|_| untaken.is_none()).map(|(_, id)| id);
        let untaken = f.context_mut().replace_closing_brackets_group(enclosing_owner);
        let owner = owner.filter(|_| untaken.is_none()).map(|(_, brackets)| brackets.group);
        let id = (closes && owner.is_none()).then(|| f.state().group_id("header_expression"));
        Self { leading, formatted, id, closing_brackets: id.or(owner).or(last_operand) }
    }
}

/// The span of the last operand of a binary `condition` when it ends with
/// closing brackets that start their line whenever it breaks.
fn last_operand_that_closes_on_own_line<'a>(
    condition: &AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<Span> {
    let mut operand = condition.as_binary()?.in_arena(f.allocator()).rhs();
    while let Some(binary) = operand.as_binary() {
        operand = binary.in_arena(f.allocator()).rhs();
    }
    closes_on_own_line(&operand, f).then(|| operand.span())
}

/// Whether `elements` hold a line break, in a multi-line text or not, or a
/// choice of layouts, such as grouped arguments, whose expanded variants break.
pub fn may_break(elements: &[FormatElement<'_>]) -> bool {
    let mut suffix_depth = 0usize;
    elements.may_directly_break()
        || elements.iter().any(|element| match element {
            FormatElement::Tag(Tag::StartLineSuffix) => {
                suffix_depth += 1;
                false
            }
            FormatElement::Tag(Tag::EndLineSuffix) => {
                suffix_depth -= 1;
                false
            }
            _ if suffix_depth > 0 => false,
            FormatElement::BestFitting(_) => true,
            FormatElement::Text { .. } => element.will_break(),
            FormatElement::Interned(interned) => may_break(interned),
            _ => false,
        })
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, EmptyStatement> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        ";".fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ConstructorInvocation<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let keyword = node.kind.as_str();
        // Only trivia separates the keyword from this position.
        let before_keyword = match (&node.type_args, &node.qualifier) {
            (Some(type_args), _) => type_args.span.end,
            (None, Some(qualifier)) => {
                f.comments().position_after_character(qualifier.span().end, b'.')
            }
            (None, None) => node.span.start,
        };
        let keyword_start = f.comments().token_start_after(before_keyword);
        let keyword_end = keyword_end(f, keyword_start);
        let close_end = argument_list_end(f, &node.args, keyword_end);
        let invocation = format_with(|f| {
            if let Some(type_args) = self.type_args() {
                format_type_arguments_before_name(f, &type_args);
            }
            keyword.fmt(f);
        });
        let content = format_with(|f| {
            if let Some(qualifier) = &node.qualifier {
                let span = qualifier.span();
                format_content_without_comments_after(
                    &self.qualifier().expect("qualifier"),
                    span.end,
                    f,
                );
                format_dot_before_nodeless_operand(span, &invocation, false, f);
            } else {
                invocation.fmt(f);
            }
            write_comments_before_call_opener(keyword_end, f);
            format_arguments(f, &self.args(), close_end);
        });
        FormatContentWithSemicolon::new(&content, close_end, node.span.end).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ExpressionStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let expression = self.expression();
        let inner = expression.inner();
        // A standalone update prints its own-line comments before the operator.
        let end = expression.span().end;
        if matches!(inner, Expression::Update(_)) {
            let end = end_before_postfix_comment(inner, Span::new(end, self.span.end), false, f);
            FormatContentWithSemicolon::new(&expression, end, self.span.end).fmt(f);
        } else {
            FormatContentWithSemicolon::new(&expression, end, self.span.end)
                .with_postfix_comments(inner, f)
                .fmt(f);
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, WhileStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let content = format_once(|f| {
            "while".fmt(f);
            space().fmt(f);
            let closing_brackets = format_header_condition(f, node.span.start, &self.condition());
            FormatStatementBody::new(&self.body()).after_closing_brackets(closing_brackets).fmt(f);
        });
        group(&content).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, DoStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let body_end = node.body.span().end;
        // Lexical scan for the keyword's first byte: the gap holds only trivia and `while`
        let while_start = f.comments().position_after_character(body_end, b'w') - 1;
        let body = self.body();
        let format_body = FormatStatementBody::new(&body);
        if matches!(node.body, Statement::Block(_)) {
            // The block's trailing pass would claim a comment past the `while`
            // keyword, so the keyword site splits the comments instead.
            "do".fmt(f);
            format_content_without_comments_after(&format_body, body_end, f);
            let comments = f.comments().comments_before_character(body_end, b'w');
            if write_comments_between_blocks(comments, f) {
                space().fmt(f);
            }
        } else {
            let content = format_once(|f| {
                "do".fmt(f);
                format_body
                    .format_before_continuation(StatementContinuation::DoWhile(while_start), f);
            });
            group(&content).fmt(f);
            write_comments_after_unbraced_body(body_end, while_start, f);
        }
        let content = format_with(|f| {
            "while".fmt(f);
            space().fmt(f);
            format_header_condition(f, while_start, &self.condition());
        });
        let close_end = f.comments().position_after_character(node.condition.span().end, b')');
        FormatContentWithSemicolon::new(&content, close_end, node.span.end).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, EnhancedForStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        // The header prints the variable's parts itself: they wrap inside the
        // `for` parentheses as dart format wraps an `if`, and the dimensions
        // group with the `:` and the iterable.
        let declaration = self.declaration();
        let declarator = declaration.declarators().get(0).expect("one loop variable");
        let dimensions = declarator.dims();
        // Own-line comments between the variable and the `:` lead the statement.
        // Those after the `:` stay with the iterable, which wraps after it.
        let variable_end = node.declaration.span.end;
        let colon_start = f.comments().position_after_character(variable_end, b':') - 1;
        let comments = f.comments().own_line_comments_before(colon_start);
        let statement_comments =
            if comments.first().is_some_and(|comment| comment.span.start > variable_end) {
                comments
            } else {
                &[]
            };
        FormatLeadingComments::Comments(statement_comments).fmt(f);
        let closing_brackets = Cell::new(None);
        let head = format_once(|f| {
            let iterable_span = node.iterable.span();
            let close_end = f.comments().position_after_character(iterable_span.end, b')');
            let name_break =
                format_header_variable_type(&declaration.modifiers(), &declaration.ty(), f);
            let name = format_once(|f| {
                let name = declarator.name();
                format_content_without_comments_after(&name, name.span.end, f);
                if dimensions.is_empty() {
                    declaration.format_trailing_comments(f);
                }
            });
            let name_start = declarator.name.span.start;
            let name_group = format_separated_name(name_start, &name, name_break, true, f);
            group(&format_once(|f| {
                if !dimensions.is_empty() {
                    format_array_type_dimensions(f, declarator.name.span.end, &dimensions);
                    write_comments_before_opener(variable_end, b':', f);
                }
                write!(f, [space(), ":"]);
                let iterable = format_once(|f| {
                    let after_iterable = Span::empty(iterable_span.end);
                    let end = end_before_postfix_comment(&node.iterable, after_iterable, false, f);
                    let comments = f.comments();
                    let has_trailing_comment =
                        comments.has_any_comment_in_range(iterable_span.end, close_end);
                    let iterable =
                        HeaderExpression::new(&self.iterable(), end, has_trailing_comment, f);
                    closing_brackets.set(iterable.closing_brackets);
                    f.write_elements(iterable.leading);
                    let formatted = format_once(|f| f.write_elements(iterable.formatted));
                    group(&formatted).with_group_id(iterable.id).fmt(f);
                });
                // The iterable takes the layouts of an assignment's right side.
                // On the next line it is a wrapped line of the `for`
                // parentheses, which wrap as dart format wraps an `if`. It
                // starts there after a line comment that trails the variable,
                // which then ends the `:`'s line.
                let ends_colon_line = dimensions.is_empty()
                    && f.comments()
                        .printed_line_comment_after(variable_end)
                        .is_some_and(|comment| !statement_comments.contains(&comment));
                let leading = f.comments().comments_before(iterable_span.start);
                // The iterable's operators wrap as a header condition's in
                // every layout, so only the chain that starts it takes the
                // layout.
                if ends_colon_line || starts_next_line(leading, Some(&node.iterable), f) {
                    let layout = AssignmentLikeLayout::BreakAfterOperator;
                    set_starting_chain_layout(&node.iterable, layout, f);
                    wrapped_indent(true, &format_args!(soft_line_break_or_space(), iterable))
                        .fmt(f);
                } else {
                    let id = f.state().group_id("enhanced_for_iterable");
                    let layout = AssignmentLikeLayout::FirstThatFits(id);
                    set_starting_chain_layout(&node.iterable, layout, f);
                    // On the `:`'s line, the iterable's wrapped lines indent
                    // past the name's line, which wraps where the name moves.
                    let iterable = f.intern(&iterable).expect("an iterable");
                    let iterable = format_with(|f| f.write_element(iterable.clone()));
                    let on_name_line = format_with(|f| match name_group {
                        Some(name) => {
                            let iterable = indent_if_group_breaks(&iterable, name);
                            indent_if_group_breaks(&iterable, name).fmt(f);
                        }
                        None => wrapped_indent(true, &iterable).fmt(f),
                    });
                    let content = format_with(|f| {
                        write!(
                            f,
                            [
                                if_group_breaks(&iterable).with_group_id(Some(id)),
                                if_group_fits_on_line(&on_name_line).with_group_id(Some(id))
                            ]
                        );
                    });
                    let content = indent_if_group_breaks(&content, id);
                    write!(
                        f,
                        [
                            group(&wrapped_indent(true, &soft_line_break_or_space()))
                                .with_group_id(Some(id))
                                .tries_layouts(),
                            indent_if_group_breaks(&content, id)
                        ]
                    );
                }
            }))
            .fmt(f);
            // The head is ungrouped, so a line suffix from these comments
            // flushes at the boundary before the `)`.
            format_trailing_comments(Span::new(node.span.start, close_end), iterable_span, 0)
                .fmt(f);
        });
        let content = format_once(|f| {
            write!(f, ["for", space(), "("]);
            let head_start = node.declaration.span.start;
            let closing_brackets =
                if let Some(id) = format_after_opening_paren_comment(f, head_start, &head) {
                    ")".fmt(f);
                    Some(id)
                } else {
                    head.fmt(f);
                    format_header_close(node.iterable.span().end, f).or(closing_brackets.get())
                };
            FormatStatementBody::new(&self.body()).after_closing_brackets(closing_brackets).fmt(f);
        });
        group(&content).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, BreakStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        if let Some(label) = self.label() {
            let content = format_with(|f| write!(f, ["break", space(), label]));
            FormatContentWithSemicolon::new(&content, label.span.end, self.span.end).fmt(f);
        } else {
            let end = keyword_end(f, self.span.start);
            FormatContentWithSemicolon::new(&"break", end, self.span.end).fmt(f);
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ContinueStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        if let Some(label) = self.label() {
            let content = format_with(|f| write!(f, ["continue", space(), label]));
            FormatContentWithSemicolon::new(&content, label.span.end, self.span.end).fmt(f);
        } else {
            let end = keyword_end(f, self.span.start);
            FormatContentWithSemicolon::new(&"continue", end, self.span.end).fmt(f);
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, SynchronizedStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        "synchronized".fmt(f);
        space().fmt(f);
        format_header_condition(f, node.span.start, &self.lock());
        format_head_body(&self.body(), f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, YieldStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_keyword_expression_statement(f, "yield", self, Some(&self.value()));
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, LabeledStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        write_node_with_terminator(&self.label(), ":", f);
        // The comments from the first that starts a line lead the statement.
        let comments = f.comments().comments_before(self.statement.span().start);
        let on_line = comments.iter().take_while(|comment| !comment.preceded_by_newline());
        FormatTrailingComments::Comments(&comments[..on_line.count()]).fmt(f);
        hard_line_break().fmt(f);
        self.statement().fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, IfStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let then_end = node.then_branch.span().end;
        let content = format_once(|f| {
            "if".fmt(f);
            space().fmt(f);
            let closing_brackets = format_header_condition(f, node.span.start, &self.condition());
            let then_branch = self.then_branch();
            let consequent =
                FormatStatementBody::new(&then_branch).after_closing_brackets(closing_brackets);
            if node.else_branch.is_some() {
                consequent.format_before_continuation(StatementContinuation::Else, f);
            } else {
                consequent.fmt(f);
            }
        });
        group(&content).fmt(f);

        let Some(else_branch) = self.else_branch() else {
            return;
        };
        if matches!(node.then_branch, Statement::Block(_)) {
            format_continuation_keyword(f, "else", then_end);
        } else {
            // An unbraced then-branch already ended its line, so the keyword breaks
            // regardless of the configured placement.
            let else_start = f.comments().position_after_character(then_end, b'e') - 1;
            write_comments_after_unbraced_body(then_end, else_start, f);
            "else".fmt(f);
        }
        let is_else_if = matches!(else_branch.inner(), Statement::If(_));
        let alternate = FormatStatementBody::new(&else_branch).with_forced_space(is_else_if);
        group(&alternate).fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ForStatement<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let is_headless = node.init.is_none() && node.condition.is_none() && node.update.is_none();
        let content = format_once(|f| {
            "for".fmt(f);
            let for_end = keyword_end(f, node.span.start);
            let open_end = f.comments().position_after_character(for_end, b'(');
            space().fmt(f);
            "(".fmt(f);
            let init_start = self.init().map_or_else(
                || f.comments().position_after_character(open_end, b';') - 1,
                |init| init.span().start,
            );
            let comments = format_with(|f| {
                format_opening_bracket_comment(init_start, f);
            });
            let clauses = format_once(|f| {
                // Each clause keeps the comments before its closing `;` or `)`. Those
                // after the `)` lead the body.
                let init_end = if let Some(init) = self.init() {
                    let end = init.span().end;
                    format_content_without_comments_after(&init, end, f);
                    end
                } else {
                    // Nothing precedes these comments, so they print in place after the
                    // `(`, and a line comment among them ends its own line. A comment
                    // that would push the `(` to a later line moves after it with them;
                    // any other before the `(` leads the next clause or the body.
                    let moved = comment_ends_line_before_opener(for_end, f);
                    let start = if moved { for_end } else { open_end };
                    let comments = f.comments().comments_before_character(start, b';');
                    let _line_comment_riding = write_trailing_comments(comments, true, f);
                    open_end
                };
                let (mut cursor, line_comment_riding) = write_for_head_slot(init_end, f);
                if !is_headless {
                    // A second pass reads a comment trailing the `;` before an empty
                    // condition's `;`, where it prints against that `;`. After a riding
                    // line comment, such comments start the next line, and the `;`
                    // follows a block comment there directly.
                    let trailing = f
                        .comments()
                        .printed_comments()
                        .last()
                        .filter(|comment| comment.span.start >= cursor);
                    match trailing {
                        Some(comment) if node.condition.is_none() => {
                            if !(line_comment_riding && comment.is_block()) {
                                soft_line_break().fmt(f);
                            }
                        }
                        _ => soft_line_break_or_space().fmt(f),
                    }
                }
                let condition_end = self.condition().map_or(cursor, |condition| {
                    format_content_without_comments_after(&condition, condition.span().end, f);
                    condition.span().end
                });
                (cursor, _) = write_for_head_slot(condition_end, f);
                if let Some(update) = self.update() {
                    soft_line_break_or_space().fmt(f);
                    format_content_without_comments_after(&update, update.span.end, f);
                    let close_end = f.comments().position_after_character(update.span.end, b')');
                    let header = Span::new(node.span.start, close_end);
                    format_trailing_comments(header, update.span, 0).fmt(f);
                } else {
                    // A line comment flushes at the head's closing break, before the `)`.
                    let _ = write_trailing_comments_before(cursor, b')', f);
                }
            });
            // The `)` starts its line after the clauses wherever they break.
            let id = f.state().group_id("for_head");
            let clauses = soft_block_indent(&clauses);
            write!(f, [group(&format_args!(comments, clauses)).with_group_id(Some(id)), ")"]);
            FormatStatementBody::new(&self.body()).after_closing_brackets(Some(id)).fmt(f);
        });
        group(&content).fmt(f);
    }
}

/// A basic `for` header clause closed by a `;`, after its content ends at
/// `anchor`: the comments before the `;`, the `;`, and the comments that end
/// its line. Returns where the `;` ends, and whether a line comment rides past
/// it, which puts the comments ending its line at the start of the next one.
fn write_for_head_slot(anchor: u32, f: &mut JavaFormatter<'_, '_>) -> (u32, bool) {
    // A line comment riding past the `;` breaks the head group, so a break
    // follows the `;`.
    let line_comment_riding = write_trailing_comments_before(anchor, b';', f);
    ";".fmt(f);
    let end = f.comments().position_after_character(anchor, b';');
    // A comment pending from before the `(` prints first, so these wait with it.
    if !f.comments().has_comment_before(end) {
        FormatTrailingComments::Comments(f.comments().end_of_line_comments_after(end)).fmt(f);
    }
    (end, line_comment_riding)
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, PrimitiveType<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        format_type_annotations(f, &self.annotations());
        // The keyword prints without Unicode escapes, as other keywords do.
        self.kind.as_str().fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, VoidType> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        "void".fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, VarType> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        "var".fmt(f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ArrayType<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let element = self.element();
        let element_end = element.span().end;
        format_content_without_comments_after(&element, element_end, f);
        let in_header = is_header_type(self.parent());
        let wrapped = type_wraps_line(f, &self.element);
        format_array_type_dimensions_with_indent(f, element_end, &self.dims(), wrapped, in_header);
    }
}
