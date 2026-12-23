// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/crates/oxc_formatter/src/print/call_like_expression/arguments.rs

use std::ops::Range;

use robusta_allocator::Vec;
use robusta_ast::{Comment, Expression, LambdaExpression, MethodCall, VariableInitializer};
use robusta_formatter_core::{
    BestFittingElement, FormatElement, FormatElements, LabelId, format_args, write,
};
use robusta_span::{GetSpan, Span};

use crate::JavaLabels;
use crate::ast_nodes::{AstNode, AstNodeListElement};
use crate::formatter::prelude::*;
use crate::formatter::separated::{format_empty_brackets, format_opening_bracket};
use crate::formatter::trivia::format_trailing_comments;
use crate::print::array_element_list::can_concisely_print_array_list;
use crate::print::call_like_expression::direct_call::{
    DirectCall, LambdaGroups, breaks_before_arguments, can_group_only_call, direct_call_arguments,
    is_nested_only_call,
};
use crate::print::lambda_expression::{
    FormatLambdaExpressionOptions, FunctionCacheMode, GroupedCallArgumentLayout, LambdaPlacement,
    body_is_breakable_direct_call, body_takes_layouts,
};
use crate::print::text_block::is_array_like_text_block;
use crate::source_text::line_breaks;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::list_rows::{
    RowEntry, Rows, list_row_width, write_block_of_fitting_lines, write_filled_row, write_rows,
};
use crate::utils::member_chain::write_moved_in_brackets;
use crate::utils::small_expression::is_small_expression;

/// An entry of an argument list: an expression in a call, or an element
/// value or pair in an annotation.
pub trait Argument<'a>: AstNodeListElement + Sized {
    /// Whether the arguments compose functions, which puts each on its own line.
    fn is_function_composition(arguments: &[Self]) -> bool;

    /// The argument of those in `range` that can break while the others stay
    /// on their line.
    fn grouped_layout(
        arguments: &AstNode<'_, 'a, Vec<'a, Self>>,
        range: Range<usize>,
        f: &JavaFormatter<'_, 'a>,
    ) -> Option<GroupedCallArgumentLayout>;

    /// The argument as a lambda, read through its parentheses, and a lambda
    /// with an expression body through its casts too.
    fn as_lambda<'e>(argument: &'e Self) -> Option<&'e LambdaExpression<'a>>;

    fn is_direct_call(argument: &Self) -> bool;

    /// Whether the argument, grouped last, is grouped only where it does not
    /// fit on a line of its own, and otherwise each argument takes its own line.
    fn prefers_own_line(argument: &Self) -> bool;

    /// How many arguments each row holds, where the list keeps the rows the
    /// source lays it out in.
    fn row_width(
        arguments: &AstNode<'_, 'a, Vec<'a, Self>>,
        f: &JavaFormatter<'_, 'a>,
    ) -> Option<usize>;
}

impl<'a> Argument<'a> for Expression<'a> {
    fn is_function_composition(arguments: &[Self]) -> bool {
        is_function_composition_args(arguments)
    }

    fn grouped_layout(
        arguments: &AstNode<'_, 'a, Vec<'a, Self>>,
        range: Range<usize>,
        f: &JavaFormatter<'_, 'a>,
    ) -> Option<GroupedCallArgumentLayout> {
        arguments_grouped_layout(arguments, range, f)
    }

    fn as_lambda<'e>(argument: &'e Self) -> Option<&'e LambdaExpression<'a>> {
        match argument.without_parentheses() {
            Expression::Lambda(lambda) => Some(lambda),
            Expression::Cast(cast) => {
                Self::as_lambda(&cast.operand).filter(|lambda| lambda.body.is_expression())
            }
            _ => None,
        }
    }

    fn is_direct_call(argument: &Self) -> bool {
        direct_call_arguments(argument).is_some()
    }

    /// An array creation, read through casts and parentheses, or a direct call, as the Google
    /// Java Style Guide prefers the break at the higher syntactic level.
    fn prefers_own_line(argument: &Self) -> bool {
        match argument {
            Expression::ArrayCreation(_) => true,
            Expression::Cast(cast) => Self::prefers_own_line(&cast.operand),
            Expression::Parenthesized(it) => Self::prefers_own_line(&it.expression),
            _ => Self::is_direct_call(argument),
        }
    }

    fn row_width(
        arguments: &AstNode<'_, 'a, Vec<'a, Self>>,
        f: &JavaFormatter<'_, 'a>,
    ) -> Option<usize> {
        list_row_width(arguments, f)
    }
}

/// An argument list whose `)` ends at `close_end`. An empty list keeps a
/// comment between its delimiters, so `foo(/* why */)` does not push the
/// comment out of the call.
pub fn format_arguments<'p, 'a, T: Argument<'a>>(
    f: &mut JavaFormatter<'_, 'a>,
    arguments: &AstNode<'p, 'a, Vec<'a, T>>,
    close_end: u32,
) where
    AstNode<'p, 'a, T>: Format<'a, JavaFormatContext<'a>>,
{
    if arguments.is_empty() {
        // A class body may follow the `)`.
        format_empty_brackets(f, "(", ")", Span::new(arguments.parent().span().start, close_end));
        return;
    }

    let direct_call = f.context_mut().take_direct_call(arguments.parent().span());
    let lambda_around = match direct_call {
        Some(DirectCall::LambdaBody(groups)) => Some(groups),
        _ => None,
    };
    let list = format_once(|f| write_arguments(arguments, lambda_around, f));
    // On one line, the parentheses, commas, and spaces take two columns for each argument.
    let separators = u32::try_from(arguments.len() * 2).unwrap_or(u32::MAX);
    let label = LabelId::of(JavaLabels::OnlyCallArguments);
    match direct_call {
        Some(DirectCall::AfterOperator(operator)) => {
            orders_layouts(operator, separators, &list).fmt(f);
        }
        Some(DirectCall::OnlyArgument) => labelled(label, &list).fmt(f),
        Some(DirectCall::LambdaBody(groups)) => {
            labelled(label, &orders_layouts(groups.body, separators, &list)).fmt(f);
        }
        None => list.fmt(f),
    }
}

/// Writes the parentheses and the `arguments`, of which there is at least one.
/// Their call is the body of the lambda that `lambda_around` places, if any.
fn write_arguments<'p, 'a, T: Argument<'a>>(
    arguments: &AstNode<'p, 'a, Vec<'a, T>>,
    lambda_around: Option<LambdaGroups>,
    f: &mut JavaFormatter<'_, 'a>,
) where
    AstNode<'p, 'a, T>: Format<'a, JavaFormatContext<'a>>,
{
    let first_start = arguments.first().expect("argument").span().start;

    // A blank line (two line breaks) after the comma between arguments puts every argument on
    // its own line. Line breaks before the comma don't count, as printing drops them.
    let has_empty_line = arguments.windows(2).any(|pair| {
        let comma = f.comments().position_after_character(pair[0].span().end, b',');
        line_breaks(f.source_text().slice_range(comma, pair[1].span().start)).nth(1).is_some()
    });
    if let Some(width) = T::row_width(arguments, f) {
        write_argument_rows(arguments, width, f);
    } else if has_empty_line || T::is_function_composition(arguments) {
        format_all_args_broken_out(arguments, true, f);
    } else if !f.comments().opening_bracket_line_comment(first_start).is_empty() {
        format_all_args_broken_out(arguments, false, f);
    } else if let Some(group_layout) = T::grouped_layout(arguments, 0..arguments.len(), f) {
        let grouped = GroupedArguments {
            lambda_around,
            ..GroupedArguments::new(arguments, 0..arguments.len(), group_layout, f)
        };
        write_grouped_arguments(&grouped, f);
    } else {
        format_all_args_broken_out(arguments, false, f);
    }
}

/// Tests if a call has multiple anonymous function like (lambda or anonymous class) arguments.
///
/// ## Examples
///
/// ```java
/// compose(sortBy(x -> x), flatten, map(x -> List.of(x, x * 2)));
/// ```
pub fn is_function_composition_args(args: &[Expression<'_>]) -> bool {
    if args.len() <= 1 {
        return false;
    }

    let mut has_seen_function_like = false;
    let is_call_with_function_argument = |call: &MethodCall| call.args.iter().any(is_function_like);

    for arg in args {
        if is_function_like(arg) {
            if has_seen_function_like {
                return true;
            }
            has_seen_function_like = true;
        } else if let Expression::MethodCall(call) = arg.without_parentheses()
            && is_call_with_function_argument(call)
        {
            return true;
        }
    }

    false
}

/// A lambda reads as an arrow function and an anonymous class as a function expression,
/// in parentheses or not.
pub fn is_function_like(expression: &Expression<'_>) -> bool {
    match expression.without_parentheses() {
        Expression::Lambda(_) => true,
        expression => expression.anonymous_class_body().is_some(),
    }
}

/// The arguments' entries, each on its own line when the list breaks, with
/// the blank lines of the source between them.
fn format_all_args_broken_out<'p, 'a, T: Argument<'a>>(
    node: &AstNode<'p, 'a, Vec<'a, T>>,
    expand: bool,
    f: &mut JavaFormatter<'_, 'a>,
) where
    AstNode<'p, 'a, T>: Format<'a, JavaFormatContext<'a>>,
{
    let last_index = node.len() - 1;
    let first_start = node.first().expect("argument").span().start;
    let last = node.last().expect("argument").span();
    let arguments = format_once(|f| {
        write!(
            f,
            [group(&format_args!(
                format_opening_bracket("(", first_start),
                soft_block_indent(&format_once(|f| {
                    for (index, argument) in node.iter().enumerate() {
                        if index > 0 {
                            match f.lines_before(argument.span()) {
                                0 | 1 => soft_line_break_or_space().fmt(f),
                                _ => empty_line().fmt(f),
                            }
                        }

                        if index == last_index {
                            format_last_delimited_entry(f, last, &argument);
                        } else {
                            write!(f, [argument, ","]);
                        }
                    }
                })),
                ")",
            ))
            .should_expand(expand)]
        );
    });
    write_moved_in_brackets(node.parent().span(), &arguments, f);
}

/// An argument list's last entry, whose span is `last`. The list has no node
/// of its own, so the entry's trailing pass is bounded here, at the `)`.
fn format_last_delimited_entry<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    last: Span,
    entry: &impl Format<'ast, JavaFormatContext<'ast>>,
) {
    format_content_without_comments_after(entry, last.end, f);
    let close = closing_parenthesis(last, f);
    format_trailing_comments(Span::new(last.start, close), last, 0).fmt(f);
}

/// The start of the `)` after the last argument, at `last`.
fn closing_parenthesis(last: Span, f: &JavaFormatter<'_, '_>) -> u32 {
    f.comments().position_after_character(last.end, b')') - 1
}

/// The arguments' entries, each on its own line. With `flat_lines`, the
/// entries are flat, and the layout fits only where the line of each does.
fn format_all_elements_broken_out<'p, 'a, T>(
    node: &AstNode<'p, 'a, Vec<'a, T>>,
    elements: impl Iterator<Item = Option<FormatElement<'a>>>,
    flat_lines: bool,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let entries = format_once(move |f| {
        for (index, element) in elements.enumerate() {
            if let Some(element) = element {
                if index > 0 {
                    if flat_lines {
                        hard_line_break().fmt(f);
                    } else {
                        soft_line_break_or_space().fmt(f);
                    }
                }

                f.write_element(element);
            }
        }
    });
    let arguments = format_once(|f| {
        if flat_lines {
            write_block_of_fitting_lines(&"(", &entries, ")", f);
        } else {
            write!(
                f,
                [group(&format_args!("(", soft_block_indent(&entries), ")")).should_expand(true)]
            );
        }
    });
    write_moved_in_brackets(node.parent().span(), &arguments, f);
}

/// The argument of those in `range` of `args` that can break while the others
/// stay on their line.
pub fn arguments_grouped_layout<'a>(
    args: &AstNode<'_, 'a, Vec<'a, Expression<'a>>>,
    range: Range<usize>,
    f: &JavaFormatter<'_, 'a>,
) -> Option<GroupedCallArgumentLayout> {
    // For exactly 2 arguments, we need to check both grouping strategies.
    // To avoid redundant `can_group_expression_argument` calls, we handle this case specially.
    if let (2, Some(first), Some(second)) =
        (range.len(), args.get(range.start), args.get(range.start + 1))
    {
        if can_group_expression_argument(&second, f) {
            return should_group_last_argument_impl(2, Some(&first), &second, f)
                .then_some(GroupedCallArgumentLayout::GroupedLastArgument);
        }

        should_group_first_argument(&first, &second, f)
            .then_some(GroupedCallArgumentLayout::GroupedFirstArgument)
    } else {
        // For other cases (not exactly 2 arguments), only check last argument grouping
        should_group_last_argument(args, range, f)
            .then_some(GroupedCallArgumentLayout::GroupedLastArgument)
    }
}

/// Checks if the first argument requires grouping
fn should_group_first_argument(
    first: &Expression,
    second: &Expression,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    match first.without_parentheses() {
        first if first.anonymous_class_body().is_some() => {}
        // Lambdas with an expression body don't get grouped as the first
        // argument, since they'll either fit entirely on the line or break
        // fully. Only a lambda with a block body can be grouped to collapse
        // the braces.
        Expression::Lambda(lambda) => {
            if lambda.body.is_expression() {
                return false;
            }
        }
        _ => return false,
    }

    if is_function_like(second)
        || matches!(second.without_parentheses(), Expression::Conditional(_))
    {
        return false;
    }

    let first_span = first.span();

    // Don't group if there are comments around the first argument:
    // - Before the first argument
    // - After the first argument (next non-whitespace is not a comma)
    // - Inside the parentheses around the first argument
    // - End-of-line comments between the first and second argument
    if f.comments().has_comment_before(first_span.start)
        || !f.source_text().next_non_whitespace_byte_is(first_span.end, b',')
        || has_comment_in_parentheses(first, f)
        || f.comments()
            .comments_in_range(first_span.end, second.span().start)
            .iter()
            .any(Comment::followed_by_newline)
    {
        return false;
    }

    is_small_expression(second)
}

/// Core logic for checking if the last argument should be grouped.
/// Takes the penultimate argument as an Expression for the 2-argument case,
/// or extracts it from the arguments array for other cases.
fn should_group_last_argument_impl<'a>(
    args_len: usize,
    penultimate: Option<&Expression>,
    last: &Expression<'a>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    // Check if penultimate and last are the same kind
    if let Some(penultimate) = penultimate
        && grouped_kind(penultimate, f).is_some()
        && grouped_kind(penultimate, f) == grouped_kind(last, f)
    {
        return false;
    }

    if has_comment_around_last_argument(penultimate.map(GetSpan::span), last.span(), f) {
        return false;
    }

    match grouped_kind(last, f) {
        Some(GroupedKind::Array) if penultimate.is_some() => {
            // Not after a lambda in a two-argument call
            if args_len == 2
                && matches!(
                    penultimate.map(Expression::without_parentheses),
                    Some(Expression::Lambda(_))
                )
            {
                return false;
            }

            // A text block is never a concise list of numbers.
            let Expression::ArrayCreation(creation) = last.without_parentheses() else {
                return true;
            };
            creation.init.as_ref().is_none_or(|init| {
                !can_concisely_print_array_list(
                    init.span,
                    init.elements.iter().map(VariableInitializer::as_expression),
                    f,
                )
            })
        }
        _ => true,
    }
}

/// Whether a comment around the last argument keeps it from grouping. The
/// argument before it, if any, ends `penultimate`.
pub fn has_comment_around_last_argument(
    penultimate: Option<Span>,
    last_span: Span,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    let has_comment_before_last = if let Some(penultimate) = penultimate {
        // Check for comments between the penultimate and last argument
        let comments = f.comments().comments_in_range(penultimate.end, last_span.start);
        comments.last().is_some_and(|&comment| {
            // Exclude end-of-line comments (treated as previous node's comment)
            // and comments followed by a comma
            !comment.followed_by_newline()
                && !f.context().source_text().next_non_whitespace_byte_is(comment.span.end, b',')
        })
            // A comment that starts its line leads the last argument and keeps
            // the line break before it, which a grouped argument cannot indent
            || comments.iter().any(Comment::preceded_by_newline)
    } else {
        f.comments().has_comment_before(last_span.start)
    };

    has_comment_before_last
        // Check for comments after the last argument, before the `)` that
        // ends the list or the `,` that ends a row of it
        || f.comments().comments_after(last_span.end).first().is_some_and(|comment| {
            !f.source_text()
                .bytes_range(last_span.end, comment.span.start)
                .iter()
                .any(|&byte| matches!(byte, b')' | b','))
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GroupedKind {
    Array,
    Cast,
    Lambda,
    AnonymousClass,
}

/// The kind of a groupable argument, for comparing the last two arguments.
/// A cast reads as an `as` expression, a text block as an array literal, and
/// parentheses as what they hold.
fn grouped_kind(expression: &Expression<'_>, f: &JavaFormatter<'_, '_>) -> Option<GroupedKind> {
    match expression.without_parentheses() {
        Expression::ArrayCreation(creation) if creation.init.is_some() => Some(GroupedKind::Array),
        expression if is_array_like_text_block(expression, f) => Some(GroupedKind::Array),
        Expression::Cast(_) => Some(GroupedKind::Cast),
        Expression::Lambda(_) => Some(GroupedKind::Lambda),
        expression if expression.anonymous_class_body().is_some() => {
            Some(GroupedKind::AnonymousClass)
        }
        _ => None,
    }
}

/// Checks if the last argument in `range` should be grouped.
fn should_group_last_argument<'a>(
    args: &AstNode<'_, 'a, Vec<'a, Expression<'a>>>,
    range: Range<usize>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    let last = args.get(range.end - 1).expect("argument");
    let penultimate = (range.len() > 1).then(|| &args[range.end - 2]);

    (can_group_expression_argument(&last, f) || can_group_only_call(args))
        && should_group_last_argument_impl(range.len(), penultimate, &last, f)
}

/// Checks if `argument` benefits from grouping in call arguments.
pub fn can_group_expression_argument(argument: &Expression<'_>, f: &JavaFormatter<'_, '_>) -> bool {
    match argument {
        Expression::ArrayCreation(creation) => creation
            .init
            .as_ref()
            .is_some_and(|init| can_group_array_argument(init.span, init.elements.is_empty(), f)),
        // The arguments format a lambda with an expression body again for the
        // call's line, with the casts around it, whose comments print once.
        Expression::Cast(cast) => {
            can_group_expression_argument(&cast.operand, f)
                && Expression::as_lambda(argument)
                    .is_none_or(|lambda| !has_comment_around(argument, lambda.span, f))
        }
        Expression::Parenthesized(parenthesized) => {
            !has_comment_in_parentheses(argument, f)
                && can_group_expression_argument(&parenthesized.expression, f)
        }
        // A lambda's place follows where its body starts, not the body's kind,
        // and a chain is placed as one lambda.
        Expression::Lambda(_) => true,
        expression => {
            is_array_like_text_block(expression, f) || expression.anonymous_class_body().is_some()
        }
    }
}

/// Whether a comment sits between the parentheses around `argument` and the
/// expression they hold.
fn has_comment_in_parentheses(argument: &Expression<'_>, f: &JavaFormatter<'_, '_>) -> bool {
    has_comment_around(argument, argument.without_parentheses().span(), f)
}

/// Whether a comment sits inside `argument`, before or after the expression at
/// `inner` that it wraps.
fn has_comment_around(argument: &Expression<'_>, inner: Span, f: &JavaFormatter<'_, '_>) -> bool {
    let outer = argument.span();
    f.comments().has_comment_in_span(Span::new(outer.start, inner.start))
        || f.comments().has_comment_in_span(Span::new(inner.end, outer.end))
}

/// Checks if an array initializer at `span` has elements or comments to
/// break over.
pub fn can_group_array_argument(span: Span, is_empty: bool, f: &JavaFormatter<'_, '_>) -> bool {
    !is_empty || f.comments().has_comment_in_span(span)
}

fn write_grouped_arguments<'p, 'a, T: Argument<'a>>(
    grouped: &GroupedArguments<'_, 'p, 'a, T>,
    f: &mut JavaFormatter<'_, 'a>,
) where
    AstNode<'p, 'a, T>: Format<'a, JavaFormatContext<'a>>,
{
    let node = grouped.node;
    let last_index = node.len() - 1;
    let last = node.last().expect("argument").span();

    // Pre-format the arguments to determine if they can be grouped.
    let elements = node
        .iter()
        .enumerate()
        .map(|(index, argument)| {
            f.intern(&format_once(|f| {
                if index == grouped.grouped_index() {
                    grouped.format_grouped(&argument, f);
                } else if index == last_index {
                    format_last_delimited_entry(f, last, &argument);
                } else {
                    argument.fmt(f);
                }
                ArgumentsFrame::Parentheses.write_after(index, node.len(), f);
            }))
        })
        .collect::<std::vec::Vec<_>>();

    grouped.write(elements, ArgumentsFrame::Parentheses, f);
}

/// The arguments in the source's rows of `width`, each row on its own line
/// between the `(` and the `)`, which take lines of their own.
fn write_argument_rows<'p, 'a, T: Argument<'a>>(
    node: &AstNode<'p, 'a, Vec<'a, T>>,
    width: usize,
    f: &mut JavaFormatter<'_, 'a>,
) where
    AstNode<'p, 'a, T>: Format<'a, JavaFormatContext<'a>>,
{
    let count = node.len();
    let first_start = node.first().expect("argument").span().start;
    let end = closing_parenthesis(node.last().expect("argument").span(), f);
    let rows = Rows { count, width, end };
    let arguments = format_once(|f| {
        format_opening_bracket("(", first_start).fmt(f);
        let mut grouped_rows = std::vec::Vec::with_capacity(count.div_ceil(width));
        let mut entries = std::vec::Vec::with_capacity(count);
        for start in (0..count).step_by(width) {
            let row = start..count.min(start + width);
            // Chosen before the row prints, as a list's grouped argument is,
            // so that the comments before it count.
            let grouped = T::grouped_layout(node, row.clone(), f)
                .map(|layout| GroupedArguments::new(node, row.clone(), layout, f));
            for index in row {
                let argument = node.get(index).expect("argument");
                let content = format_with(|f| match &grouped {
                    Some(grouped) if index == grouped.grouped_index() => {
                        grouped.format_grouped(&argument, f);
                    }
                    _ => argument.fmt(f),
                });
                entries.push(RowEntry::format(&argument, &content, index, rows, f));
            }
            grouped_rows.push(grouped);
        }
        let rows = format_with(|f| {
            write_rows(f, width, &entries, |f, start, row| {
                let comma_after_last = start + width < count;
                let frame = ArgumentsFrame::Row { entries: row, comma_after_last };
                match &grouped_rows[start / width] {
                    // A blank line inside the row keeps the row's lines.
                    Some(grouped) if !row[1..].iter().any(|entry| entry.blank_before) => {
                        let elements = row
                            .iter()
                            .enumerate()
                            .map(|(index, entry)| {
                                f.intern(&format_with(|f| {
                                    if let Some(element) = &entry.element {
                                        f.write_element(element.clone());
                                    }
                                    frame.write_after(index, row.len(), f);
                                }))
                            })
                            .collect();
                        grouped.write(elements, frame, f);
                    }
                    _ => write_filled_row(f, row, comma_after_last),
                }
            });
        });
        write!(f, [block_indent(&rows), ")"]);
    });
    write_moved_in_brackets(node.parent().span(), &arguments, f);
}

/// Where grouped arguments are written.
#[derive(Clone, Copy)]
enum ArgumentsFrame<'r, 'a> {
    /// The whole list, between its `(` and `)`.
    Parentheses,
    /// A row of a list kept in rows, with a comma after its last argument
    /// unless it ends the list.
    Row { entries: &'r [RowEntry<'a>], comma_after_last: bool },
}

impl<'a> ArgumentsFrame<'_, 'a> {
    /// The arguments' `elements` without a grouped argument: in parentheses,
    /// each on its own line, and on a row, filling its lines. With
    /// `flat_lines`, each is flat on its own line, and the layout fits only
    /// where the line of each does.
    fn write_broken_out<'p, T>(
        self,
        node: &AstNode<'p, 'a, Vec<'a, T>>,
        elements: impl Iterator<Item = Option<FormatElement<'a>>>,
        flat_lines: bool,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        match self {
            Self::Parentheses => format_all_elements_broken_out(node, elements, flat_lines, f),
            Self::Row { entries, comma_after_last } if !flat_lines => {
                write_filled_row(f, entries, comma_after_last);
            }
            Self::Row { .. } => {
                let mut elements = elements.flatten();
                let first = elements.next();
                let rest = format_once(|f| {
                    for element in elements {
                        hard_line_break().fmt(f);
                        f.write_element(element);
                    }
                });
                let first =
                    format_once(|f| first.into_iter().for_each(|first| f.write_element(first)));
                group(&format_args!(first, indent(&rest))).fits_all_lines(true).fmt(f);
            }
        }
    }

    /// Writes what follows the argument at `index` of `count`: on a row, the
    /// comments on its line, and the comma after it.
    fn write_after(self, index: usize, count: usize, f: &mut JavaFormatter<'_, 'a>) {
        let comma = match self {
            Self::Parentheses => index + 1 < count,
            Self::Row { entries, comma_after_last } => {
                if let Some(comments) = &entries[index].comments_on_line {
                    f.write_element(comments.clone());
                }
                comma_after_last || index + 1 < count
            }
        };
        if comma {
            ",".fmt(f);
        }
    }

    fn has_parentheses(self) -> bool {
        matches!(self, Self::Parentheses)
    }
}

/// Arguments of a list, or of a row of one, that can break inside one grouped
/// argument while the others stay on their line.
struct GroupedArguments<'n, 'p, 'a, T> {
    node: &'n AstNode<'p, 'a, Vec<'a, T>>,
    /// The arguments' indices in `node`.
    range: Range<usize>,
    layout: GroupedCallArgumentLayout,
    /// How a grouped last lambda whose body takes the layouts is placed, on the
    /// line of the other arguments or on a line of its own.
    placement: Option<LambdaPlacement>,
    /// The groups of the lambda whose body is the call of these arguments.
    /// Where they start that call on an outer call's line, an only argument is
    /// nested too deep to share the line.
    lambda_around: Option<LambdaGroups>,
}

impl<'n, 'p, 'a, T: Argument<'a>> GroupedArguments<'n, 'p, 'a, T>
where
    AstNode<'p, 'a, T>: Format<'a, JavaFormatContext<'a>>,
{
    fn new(
        node: &'n AstNode<'p, 'a, Vec<'a, T>>,
        range: Range<usize>,
        layout: GroupedCallArgumentLayout,
        f: &JavaFormatter<'_, 'a>,
    ) -> Self {
        let lambda = layout
            .is_grouped_last()
            .then(|| &node[range.end - 1])
            .and_then(T::as_lambda)
            .filter(|lambda| body_takes_layouts(lambda, f));
        let placement = lambda.map(|lambda| {
            let is_only = node.len() == 1 && !is_nested_only_call(node.parent());
            let has_direct_call = is_only && body_is_breakable_direct_call(lambda);
            let groups = LambdaGroups {
                argument: f.state().group_id("lambda_argument"),
                body: f.state().group_id("lambda_body"),
            };
            LambdaPlacement { groups, is_only, has_direct_call, opens_beside: false }
        });
        Self { node, range, layout, placement, lambda_around: None }
    }

    fn grouped_index(&self) -> usize {
        if self.layout.is_grouped_first() { self.range.start } else { self.range.end - 1 }
    }

    /// Formats the grouped argument. A lambda caches its signature and body,
    /// so that its grouped format reuses them. A comment beside the argument
    /// keeps it from grouping, so the comments after it follow the list's `)`,
    /// as before a class body, and stay pending.
    fn format_grouped(&self, argument: &AstNode<'p, 'a, T>, f: &mut JavaFormatter<'_, 'a>) {
        if T::is_direct_call(argument) {
            f.context_mut().push_direct_call(argument.span(), DirectCall::OnlyArgument);
        }
        if let Some(lambda) = T::as_lambda(argument) {
            let options = FormatLambdaExpressionOptions {
                cache_mode: FunctionCacheMode::Cache,
                placement: self.placement,
                ..FormatLambdaExpressionOptions::default()
            };
            f.context_mut().set_lambda_options(lambda.span, options);
        }
        format_content_without_comments_after(argument, argument.span().end, f);
    }

    /// Formats the grouped `argument`, which is `lambda`, for the line of the
    /// other arguments, as `placement` places it, from its cached signature
    /// and body.
    fn format_on_call_line(
        &self,
        argument: &AstNode<'p, 'a, T>,
        lambda: &LambdaExpression<'a>,
        placement: Option<LambdaPlacement>,
        frame: ArgumentsFrame<'_, 'a>,
        f: &mut JavaFormatter<'_, 'a>,
    ) -> Option<FormatElement<'a>> {
        f.intern(&format_once(|f| {
            let options = FormatLambdaExpressionOptions {
                cache_mode: FunctionCacheMode::Cache,
                call_argument_layout: Some(self.layout),
                in_argument_row: !frame.has_parentheses(),
                placement,
                ..FormatLambdaExpressionOptions::default()
            };
            f.context_mut().set_lambda_options(lambda.span, options);
            format_content_without_comments_after(argument, argument.span().end, f);
            frame.write_after(self.grouped_index() - self.range.start, self.range.len(), f);
        }))
    }

    /// Writes the arguments' `elements` without a grouped argument, a placed
    /// lambda on a line of its own.
    fn write_broken_out(
        &self,
        elements: &[Option<FormatElement<'a>>],
        frame: ArgumentsFrame<'_, 'a>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        if let Some(placement) = self.placement {
            placement.note_argument_group(true, f);
        }
        frame.write_broken_out(self.node, elements.iter().cloned(), false, f);
    }

    /// Writes the arguments' `elements`, each with the comma after it, as the
    /// first of their layouts that fits.
    fn write(
        &self,
        mut elements: std::vec::Vec<Option<FormatElement<'a>>>,
        frame: ArgumentsFrame<'_, 'a>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let node = self.node;
        let group_layout = self.layout;
        let grouped_index = self.grouped_index() - self.range.start;
        let breaks = |element: &Option<FormatElement<'a>>| {
            element.as_ref().is_some_and(FormatElement::will_break)
        };
        let grouped_breaks = breaks(&elements[grouped_index]);
        let non_grouped_breaks = elements
            .iter()
            .enumerate()
            .any(|(index, element)| index != grouped_index && breaks(element));

        // If any of the not grouped elements break, then fall back to the variant where
        // all arguments are printed in expanded mode.
        if non_grouped_breaks {
            return self.write_broken_out(&elements, frame, f);
        }

        // A direct call that breaks before its arguments cannot start on the
        // outer call's line.
        let breaks_before_arguments =
            grouped_breaks && breaks_before_arguments(elements[grouped_index].as_slice());
        let argument = node.get(self.grouped_index()).expect("argument");
        let is_direct_call = T::is_direct_call(&argument);
        if is_direct_call && breaks_before_arguments {
            return self.write_broken_out(&elements, frame, f);
        }

        // First write the most expanded variant because it needs `arguments`.
        let most_expanded = best_fitting_variant(f, |f| self.write_broken_out(&elements, frame, f));

        // Each argument flat on its own line, where every line then fits.
        let flat_lines =
            (group_layout.is_grouped_last() && !grouped_breaks && T::prefers_own_line(&argument))
                .then(|| {
                    best_fitting_variant(f, |f| {
                        frame.write_broken_out(node, elements.iter().cloned(), true, f);
                    })
                });

        // Now reformat the first or last argument if it happens to be a lambda.
        // The grouped lambda removes the soft line breaks from its parameters.
        //
        // This caches the lambda's body when it is first formatted, so a body that
        // contains another call with a lambda as first or last argument is not
        // formatted again for each layout, which would be quadratic.
        let lambda = T::as_lambda(&argument);
        if let Some(lambda) = lambda {
            let params = lambda.params.span;

            // Turns out, using the grouped layout isn't a good fit because some parameters of the
            // grouped lambda break. In that case, fall back to the all args expanded formatting.
            // This back tracking is required because testing if the grouped argument breaks would
            // also return `true` if any content of the lambda body breaks. But, as far as this is
            // concerned, it's only interested if any content in the signature breaks.
            let Some(cached_element) = f.context().get_cached_element(&params) else {
                unreachable!("The parameters should have already been formatted and cached");
            };

            // Remove soft lines from the cached parameters and check if they would break.
            // If they break even without soft lines, we need to use the expanded layout.
            let interned = f.intern(&format_once(|f| {
                f.remove_soft_lines(|f| f.write_element(cached_element));
            }));

            if let Some(interned) = interned {
                if interned.will_break() {
                    return self.write_broken_out(&elements, frame, f);
                }

                // No break; it should print the element without soft lines.
                f.context_mut().cache_element(&params, interned);
            }

            // A placed lambda keeps its first format, for a line of its own.
            if self.placement.is_none() {
                elements[grouped_index] =
                    self.format_on_call_line(&argument, lambda, None, frame, f);
            }
        }

        // In the grouped layouts a list's closing parenthesis shares its line.
        let parentheses = frame.has_parentheses();
        let (open, close) = (parentheses.then_some("("), parentheses.then_some(")"));
        // The variant that places the last lambda with `placement`.
        let placed_variant = |placement: LambdaPlacement, f: &mut JavaFormatter<'_, 'a>| {
            let lambda = lambda.expect("a placed lambda");
            let on_call_line =
                self.format_on_call_line(&argument, lambda, Some(placement), frame, f);
            best_fitting_variant(f, |f| {
                placement.write(&elements, on_call_line.as_ref(), parentheses, f);
            })
        };
        // Write the second variant that forces the group of the first/last argument to expand.
        let middle_variant = if let Some(placement) = self.placement {
            let opens_beside = placement.has_direct_call && !breaks_before_arguments;
            placed_variant(LambdaPlacement { opens_beside, ..placement }, f)
        } else {
            best_fitting_variant(f, |f| {
                write!(
                    f,
                    [
                        open,
                        format_with(|f| {
                            let mut joiner = f.join_with(soft_line_break_or_space());

                            for (i, element) in elements.iter().enumerate() {
                                if i == grouped_index {
                                    joiner.entry(
                                        &group(&format_with(|f| {
                                            if let Some(arg_element) = element.clone() {
                                                f.write_element(arg_element);
                                            }
                                        }))
                                        .should_expand(true)
                                        // The other arguments follow its closing line.
                                        .fits_last_line(group_layout.is_grouped_first()),
                                    );
                                } else {
                                    joiner.entry(&format_with(|f| {
                                        if let Some(arg_element) = element.clone() {
                                            f.write_element(arg_element);
                                        }
                                    }));
                                }
                            }
                        }),
                        close
                    ]
                );
            })
        };

        // If the grouped content breaks, then we can skip the most_flat variant,
        // since we already know that it won't be fitting on a single line.
        let most_flat = if grouped_breaks {
            write!(f, [expand_parent()]);
            None
        } else {
            // Write the most flat variant with the first or last argument grouped.
            Some(best_fitting_variant(f, |f| {
                if let Some(placement) = self.placement {
                    placement.note_argument_group(false, f);
                }
                write!(
                    f,
                    [
                        open,
                        format_once(|f| {
                            // Flat, the placed lambda takes its body beside the `->`.
                            f.join_with(soft_line_break_or_space()).entries(elements.iter().map(
                                |element| {
                                    format_once(move |f| {
                                        if let Some(element) = element.clone() {
                                            f.write_element(element);
                                        }
                                    })
                                },
                            ));
                        }),
                        close,
                    ]
                );
            }))
        };

        // Where the lambda around starts this call on an outer call's line, a
        // call starts on the next line, and a lambda is placed as one of
        // several arguments is. Only this variant differs, so the arguments
        // that the variants share are not repeated for each lambda around them.
        let is_only_lambda = self.placement.is_some_and(|placement| placement.is_only);
        let around = self.lambda_around.filter(|_| is_direct_call || is_only_lambda);
        let middle_variant = if let Some(around) = around {
            let nested_variant = self.placement.map_or(most_expanded, |placement| {
                let placement =
                    LambdaPlacement { is_only: false, opens_beside: false, ..placement };
                placed_variant(placement, f)
            });
            best_fitting_variant(f, |f| {
                around.write(
                    &format_with(|f| write_variant_content(nested_variant, f)),
                    &format_with(|f| write_variant_content(middle_variant, f)),
                    f,
                );
            })
        } else {
            middle_variant
        };

        let variants = most_flat.into_iter().chain(flat_lines);
        let variants = Vec::from_iter_in(variants.chain([middle_variant, most_expanded]), f);
        // SAFETY: Safe because variants is guaranteed to contain at least 2 entries:
        // * most flat (optional)
        // * each argument flat on its own line (optional)
        // * middle
        // * most expanded
        // ... and best fitting only requires the most flat/and expanded.
        unsafe {
            f.write_element(FormatElement::BestFitting(BestFittingElement::from_vec_unchecked(
                variants,
            )));
        }
    }
}

/// Writes the content of `variant`, a best fitting one, without the entry around it.
fn write_variant_content<'a>(variant: &'a [FormatElement<'a>], f: &mut JavaFormatter<'_, 'a>) {
    for element in &variant[1..variant.len() - 1] {
        f.write_element(element.clone());
    }
}

impl LambdaPlacement {
    /// Notes whether the group before the arguments breaks, in a layout that
    /// does not write it, for the body of the lambda, which reads it.
    fn note_argument_group(self, breaks: bool, f: &mut JavaFormatter<'_, '_>) {
        if self.has_direct_call {
            let nothing = format_with(|_| {});
            let note = group(&nothing).with_group_id(Some(self.groups.argument));
            if breaks { note.expand_alone().fmt(f) } else { note.fmt(f) }
        }
    }

    /// Writes the arguments with a last lambda whose body takes the layouts, as
    /// a variant that breaks the lambda's line: the lambda `on_call_line`, or
    /// as in `elements`, the arguments each with its comma, on a line of its
    /// own as every argument then is. The group before it tries each layout of
    /// the body on the call's line, then on a line of its own. Without
    /// `parentheses`, the arguments are a row, and the first stays at its start.
    fn write<'a>(
        self,
        elements: &[Option<FormatElement<'a>>],
        on_call_line: Option<&FormatElement<'a>>,
        parentheses: bool,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let (on_own_line, leading) = elements.split_last().expect("argument");
        let leading = format_with(|f| {
            if parentheses {
                soft_line_break().fmt(f);
            }
            for element in leading.iter().flatten() {
                f.write_element(element.clone());
                soft_line_break_or_space().fmt(f);
            }
        });
        let write = |element: Option<&FormatElement<'a>>, f: &mut JavaFormatter<'_, 'a>| {
            if let Some(element) = element {
                f.write_element(element.clone());
            }
        };
        let call_line = format_with(|f| write(on_call_line, f));
        let own_line = format_with(|f| write(on_own_line.as_ref(), f));
        let placement = self.groups.argument;
        let lambda = format_with(|f| {
            write!(
                f,
                [
                    if_group_fits_on_line(&call_line).with_group_id(Some(placement)),
                    if_group_breaks(&own_line).with_group_id(Some(placement)),
                ]
            );
        });
        // On the call's line, the lambda writes the break before the `)`, as
        // its own parentheses close on that line too.
        let line_break = soft_line_break();
        let line_before_close = if_group_breaks(&line_break).with_group_id(Some(placement));
        write!(
            f,
            [
                group(&format_args!(parentheses.then_some("("), indent(&leading)))
                    .with_group_id(Some(placement))
                    .tries_layouts()
                    .nests_layouts(true)
                    .tries_line_first(self.is_only),
                group(&format_args!(
                    indent_if_group_breaks(&lambda, placement),
                    parentheses.then_some(line_before_close)
                ))
                .should_expand(true),
                parentheses.then_some(")")
            ]
        );
    }
}
