// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/crates/oxc_formatter/src/utils/assignment_like.rs

use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::formatter::trivia::{
    FormatTrailingComments, comments_before_break, is_alignable_block_comment,
};
use crate::print::array_dimension::{
    array_type_dimensions_wrap_line, format_array_type_dimensions,
};
use crate::print::call_like_expression::direct_call::{DirectCall, direct_call_arguments};
use crate::print::lambda_expression::body_takes_layouts;
use crate::print::text_block::{breaks_before_text_block, is_text_block};
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::member_chain::{
    MovedInOperand, starting_chain, write_closing_brackets_group, write_moved_in_operand,
};
use crate::utils::statement_body::format_on_wrapped_line;
use robusta_ast::{
    AssignmentExpression, Comment, ElementValue, ElementValuePair, Expression, VariableDeclarator,
};
use robusta_formatter_core::{GroupId, GroupMode, format_args, write};
use robusta_span::{GetSpan, Span};

#[derive(Clone, Copy)]
pub enum AssignmentLike<'a, 'b> {
    VariableDeclarator(&'b AstNode<'b, 'a, VariableDeclarator<'a>>),
    AssignmentExpression(&'b AstNode<'b, 'a, AssignmentExpression<'a>>),
    ElementValuePair(&'b AstNode<'b, 'a, ElementValuePair<'a>>),
}

/// How an assignment-like breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignmentLikeLayout {
    /// The first layout that fits: the right-hand side on the operator's line
    /// or the next, on one line, breaking inside with its first operand on one
    /// line, or with its first operand broken too. The id is that of the group
    /// that breaks after the operator.
    FirstThatFits(GroupId),
    /// First break after the operator, then the right-hand side on its own line.
    BreakAfterOperator,
    /// Break only inside the right-hand side.
    NeverBreakAfterOperator,
}

/// The comments from `start` that trail the left side, up to `operator`:
/// those ending its line, or else those before `operator` when none starts a
/// line.
pub fn left_trailing_comments<'a>(
    start: u32,
    operator: u8,
    f: &JavaFormatter<'_, 'a>,
) -> &'a [Comment] {
    let comments = f.comments();
    let end_of_line_comments = comments.end_of_line_comments_after(start);
    if end_of_line_comments.is_empty() {
        let before_operator = comments.comments_before_character(start, operator);
        if before_operator.iter().any(Comment::preceded_by_newline) { &[] } else { before_operator }
    } else {
        end_of_line_comments
    }
}

impl GetSpan for AssignmentLike<'_, '_> {
    fn span(&self) -> Span {
        match self {
            Self::VariableDeclarator(declarator) => declarator.span,
            Self::AssignmentExpression(assignment) => assignment.span,
            Self::ElementValuePair(pair) => pair.span,
        }
    }
}

impl<'a, 'b> AssignmentLike<'a, 'b> {
    /// Writes the left side without the comments before the operator.
    fn write_left(&self, f: &mut JavaFormatter<'_, 'a>) {
        match self {
            Self::VariableDeclarator(declarator) => {
                let name_end = declarator.name.span.end;
                if declarator.init.is_some() || !declarator.dims.is_empty() {
                    format_content_without_comments_after(&declarator.name(), name_end, f);
                } else {
                    declarator.name().fmt(f);
                }
                format_array_type_dimensions(f, name_end, &declarator.dims());
            }
            Self::AssignmentExpression(assignment) => {
                let target_end = assignment.target.span().end;
                format_content_without_comments_after(&assignment.target(), target_end, f);
            }
            Self::ElementValuePair(pair) => {
                let name = pair.name();
                format_content_without_comments_after(&name, name.span.end, f);
            }
        }
    }

    /// The comments before the operator that stay on the left side.
    fn write_left_trailing_comments(&self, f: &mut JavaFormatter<'_, 'a>) {
        let comments = left_trailing_comments(self.left_end(), b'=', f);
        // A multi-line block ending the line moves to its own line above the right side.
        if !comments
            .last()
            .is_some_and(|comment| comment.is_multiline_block() && comment.followed_by_newline())
        {
            FormatTrailingComments::Comments(comments).fmt(f);
        }
    }

    /// Whether the operator keeps its line after the comments that end the left
    /// side's line: in front of a line comment among them, it would bring the
    /// comments after it onto that line when a line comment ends the operator's
    /// line. Block comments that end it lead the right side instead, as after
    /// any line comment the left side's line ends with.
    fn keeps_operator_line(&self, operator_end: u32, f: &JavaFormatter<'_, 'a>) -> bool {
        let left_end = self.left_end();
        let last_before_operator = left_trailing_comments(left_end, b'=', f)
            .iter()
            .rfind(|comment| comment.span.end < operator_end);
        // The line comment must be the last before the operator: one on a line
        // of its own after it would stay between them.
        last_before_operator.is_some_and(Comment::is_line)
            && f.comments().comments_before_character(left_end, b'=').last() == last_before_operator
            && f.comments()
                .comments_trailing_on_line_after(operator_end)
                .last()
                .is_some_and(Comment::is_line)
    }

    fn operator(&self) -> &'static str {
        match self {
            Self::AssignmentExpression(assignment) => assignment.op.as_str(),
            _ => "=",
        }
    }

    fn write_operator(&self, f: &mut JavaFormatter<'_, 'a>) {
        write!(f, [space(), self.operator()]);
    }

    /// End of the left-hand side, before the operator and any comments around it.
    pub fn left_end(&self) -> u32 {
        match self {
            Self::VariableDeclarator(declarator) => declarator
                .dims
                .last()
                .map_or(declarator.name.span.end, |dimension| dimension.span.end),
            Self::AssignmentExpression(assignment) => assignment.target.span().end,
            Self::ElementValuePair(pair) => pair.name.span.end,
        }
    }

    /// The line comment the left side printed last, which ends its line.
    fn riding_comment(&self, f: &JavaFormatter<'_, 'a>) -> Option<Comment> {
        f.comments().printed_line_comment_after(self.left_end())
    }

    /// Whether a comment that ends its line comes before the `[` of one of the
    /// left side's dimensions, so the operator and the right side continue a
    /// wrapped line.
    fn left_wraps_line(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        match self {
            Self::VariableDeclarator(declarator) => {
                array_type_dimensions_wrap_line(f, declarator.name.span.end, &declarator.dims)
            }
            _ => false,
        }
    }

    /// Position just past the operator when a comment is pending before the right side;
    /// `None` otherwise, nothing to hide or reorder then.
    fn commented_operator_position(&self, f: &JavaFormatter<'_, 'a>) -> Option<u32> {
        let comments = f.comments();
        if !comments.has_comment_before(self.right_start()) {
            return None;
        }
        // Every assignment operator ends with its only `=`.
        Some(comments.position_after_character(self.left_end(), b'='))
    }

    fn has_only_left_hand_side(&self) -> bool {
        match self {
            Self::VariableDeclarator(declarator) => declarator.init.is_none(),
            _ => false,
        }
    }

    /// The comments on the operator's line after it, which print right after the operator: up to
    /// a line comment ending the line (`= /* c */ // d`), or block comments before the code they
    /// lead (`= /* c */ x`). A block comment that starts its line before the operator joins them
    /// (`x\n/* c */ = y`). Other deferred comments, alignable block comments, and blocks after a
    /// riding line comment lead the right side.
    fn operator_line_run(&self, operator_end: u32, f: &JavaFormatter<'_, 'a>) -> &'a [Comment] {
        let comments = f.comments();
        let has_riding_comment = self.riding_comment(f).is_some();
        let leading = comments.comments_before(self.right_start());
        // A block comment that starts a line before code counts as on the operator's line, where
        // the fallback for a line too long prints it. One before the operator moves after it,
        // joined by the comments after the operator on its line.
        let ends_line = |run: &[Comment]| {
            run.last().is_some_and(|last| last.is_line() || last.followed_by_newline())
        };
        let run = match leading.first() {
            Some(&first) if first.is_block() && first.preceded_by_newline() => {
                let mut run = comments.same_line_comments_after(first.span.start);
                if !ends_line(run) && run.len() == comments.comments_before(operator_end).len() {
                    let after = comments.same_line_comments_after(operator_end).len();
                    run = &leading[..run.len() + after];
                }
                if ends_line(run) {
                    return &[];
                }
                run
            }
            _ if comments.has_comment_before(operator_end) => return &[],
            _ => comments.same_line_comments_after(operator_end),
        };
        let is_kept = if run.last().is_some_and(Comment::is_line) {
            !has_riding_comment || run.len() == 1
        } else {
            !has_riding_comment
                && !run.iter().any(|&comment| is_alignable_block_comment(comment, f))
        };
        if is_kept { run } else { &[] }
    }

    fn write_right(&self, f: &mut JavaFormatter<'_, 'a>) {
        match self {
            Self::VariableDeclarator(declarator) => {
                declarator.init().expect("only the left side is written without an init").fmt(f);
            }
            Self::AssignmentExpression(assignment) => assignment.value().fmt(f),
            Self::ElementValuePair(pair) => pair.value().fmt(f),
        }
    }

    /// The layout of the right side, which the `leading` comments lead. An
    /// annotation's value has its own: an array or a text block starts on the
    /// operator's line, and any other value moves to the next line where it does
    /// not fit there.
    fn layout(
        &self,
        has_line_comment_on_operator_line: bool,
        leading: &[Comment],
        f: &JavaFormatter<'_, 'a>,
    ) -> AssignmentLikeLayout {
        let right = self.right_expression();
        if has_line_comment_on_operator_line || starts_next_line(leading, right.as_deref(), f) {
            return AssignmentLikeLayout::BreakAfterOperator;
        }
        let Self::ElementValuePair(pair) = self else {
            return AssignmentLikeLayout::FirstThatFits(f.state().group_id("assignment_like"));
        };
        if matches!(pair.value, ElementValue::Array(_))
            || right.as_deref().is_some_and(is_text_block)
        {
            AssignmentLikeLayout::NeverBreakAfterOperator
        } else {
            AssignmentLikeLayout::BreakAfterOperator
        }
    }

    fn right_start(&self) -> u32 {
        match self {
            Self::VariableDeclarator(declarator) => {
                declarator.init.as_ref().map_or(declarator.span.end, |init| init.span().start)
            }
            Self::AssignmentExpression(assignment) => assignment.value.span().start,
            Self::ElementValuePair(pair) => pair.value.span().start,
        }
    }

    /// The right side when it is an expression, not an array initializer or annotation.
    fn right_expression(&self) -> Option<AstNode<'b, 'a, Expression<'a>>> {
        match self {
            Self::VariableDeclarator(declarator) => {
                declarator.init().and_then(|init| init.as_expression())
            }
            Self::AssignmentExpression(assignment) => Some(assignment.value()),
            Self::ElementValuePair(pair) => pair.value().as_expression(),
        }
    }
}

/// Whether the code after an operator starts the next line whatever its
/// layout. Only a leading comment followed by a newline or an alignable block
/// comment forces the break, and with `text_blocks`, an opening `"""` starts a
/// wrapped line.
pub fn starts_next_line<'c>(
    leading: impl IntoIterator<Item = &'c Comment>,
    code: Option<&Expression<'_>>,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    leading
        .into_iter()
        .any(|&comment| comment.followed_by_newline() || is_alignable_block_comment(comment, f))
        || code.is_some_and(|code| breaks_before_text_block(code, f))
}

/// Whether the code after a `->` or an enhanced `for`'s `:`, which `leading`
/// comments lead, starts the next line whatever its layout: after a comment
/// that starts its line, which stays there, or where [`starts_next_line`]
/// says so.
pub fn starts_next_line_after_comments<'c>(
    leading: impl IntoIterator<Item = &'c Comment> + Clone,
    code: Option<&Expression<'_>>,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    leading.clone().into_iter().any(Comment::preceded_by_newline)
        || starts_next_line(leading, code, f)
}

/// The line break after an operator, in the group `group_id`, before code that
/// takes the first of the layouts of an assignment's right side that fits.
/// The code follows in `indent_if_group_breaks` with the same id. With
/// `nests_layouts`, the code is a lambda whose body takes the layouts after its
/// `->`, each tried with the lambda on the operator's line and then on the
/// next line. `mode` tells whether the line break stays flat while a layout
/// around it is measured.
pub fn layouts_line_break<'a>(
    group_id: GroupId,
    nests_layouts: bool,
    mode: GroupMode,
) -> impl Format<'a, JavaFormatContext<'a>> {
    format_with(move |f| {
        group(&indent(&soft_line_break_or_space()))
            .with_group_id(Some(group_id))
            .with_mode(mode)
            .tries_layouts()
            .nests_layouts(nests_layouts)
            .fmt(f);
    })
}

/// Hands `layout` to the binary expression or method chain that `code` is,
/// or to the method chain that starts the test of the conditional `code` is.
/// It needs the layout inside its `write`, which is reached through the
/// generated `fmt`, so the span-keyed context slot hands it across that frame.
/// Only the first layout that fits changes how a binary expression's
/// operators indent, so any other goes to the method chain that starts it. The
/// arguments of a direct call order those layouts by their width.
pub fn set_operands_layout(
    code: &Expression<'_>,
    layout: AssignmentLikeLayout,
    f: &mut JavaFormatter<'_, '_>,
) {
    if let AssignmentLikeLayout::FirstThatFits(group_id) = layout
        && direct_call_arguments(code).is_some_and(|arguments| arguments.len() > 1)
    {
        f.context_mut().push_direct_call(code.span(), DirectCall::AfterOperator(group_id));
    }
    if matches!(code, Expression::Binary(_) | Expression::Instanceof(_))
        && matches!(layout, AssignmentLikeLayout::FirstThatFits(_))
    {
        f.context_mut().set_assignment_layout(code.span(), layout);
    } else {
        set_starting_chain_layout(code, layout, f);
    }
}

/// Hands `layout` to the method chain that starts `code`, or the test of the
/// conditional `code` is, past the operators before it, which do not take it.
pub fn set_starting_chain_layout(
    code: &Expression<'_>,
    layout: AssignmentLikeLayout,
    f: &mut JavaFormatter<'_, '_>,
) {
    let chain = match code {
        // The test's operators indent past the `?` and `:` in every layout.
        Expression::Conditional(conditional) => starting_chain(&conditional.condition),
        code => starting_chain(code),
    };
    if let Some(chain) = chain {
        f.context_mut().set_assignment_layout(chain.span, layout);
    }
}

impl<'a> Format<'a, JavaFormatContext<'a>> for AssignmentLike<'a, '_> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        if self.has_only_left_hand_side() {
            self.write_left(f);
            return;
        }

        // The layout depends on how the left side formats, so it goes to a scratch buffer first.
        // The left side's trailing run stops at the operator: comments past it print after the
        // operator or lead the right side.
        let operator_end = self.commented_operator_position(f);
        let keeps_operator_line = operator_end.is_some_and(|end| self.keeps_operator_line(end, f));
        let view_limit =
            operator_end.map(|end| f.context_mut().comments_mut().limit_comments_up_to(end));
        let formatted_left = f.format_to_vec(|f| {
            self.write_left(f);
            if operator_end.is_some() {
                self.write_left_trailing_comments(f);
            }
        });
        if let Some(view_limit) = view_limit {
            f.context_mut().comments_mut().restore_view_limit(view_limit);
        }
        let left_end = self.left_end();
        let riding_comment = self.riding_comment(f);
        let operator_line_run = operator_end.map_or(&[][..], |end| self.operator_line_run(end, f));
        // The comments after the run lead the right side.
        let leading = &f.comments().comments_before(self.right_start())[operator_line_run.len()..];
        // A line comment on the operator's line, before it (printed by the left side) or after
        // it (the run): the pending `line_suffix` must be followed by the break.
        // Kept on its own line, the operator's line holds only the comments after it.
        let operator_line_run = match operator_end {
            Some(end) if keeps_operator_line => f.comments().comments_trailing_on_line_after(end),
            _ => operator_line_run,
        };
        let has_line_comment_on_operator_line =
            operator_line_run.last().is_some_and(Comment::is_line)
                || !keeps_operator_line
                    && riding_comment.is_some_and(|comment| {
                        comment.span.start > left_end
                            || f.comments().unprinted_comments().first().is_some_and(|next| {
                                next.is_block()
                                    && next.span.start >= left_end
                                    && next.span.end <= self.right_start()
                            })
                    });
        // Block comments on the operator's line stay there while it fits; this group breaks before
        // them when it does not.
        let comment_break = operator_line_run
            .last()
            .is_some_and(Comment::is_block)
            .then(|| f.state().group_id("operator_line_comments"));
        let layout = match self.layout(has_line_comment_on_operator_line, leading, f) {
            // The code such comments lead starts the next line where it does not fit after them.
            AssignmentLikeLayout::FirstThatFits(_) if comment_break.is_some() => {
                AssignmentLikeLayout::BreakAfterOperator
            }
            layout => layout,
        };

        let left = format_once(move |f| {
            for element in formatted_left {
                f.write_element(element);
            }
        });
        // The code after an assignment in parentheses follows the closing
        // brackets that end its value, or they move in to line up with it.
        let brackets = f.context_mut().take_closing_brackets_group(self.span());
        let moved_in = f.context_mut().take_moved_in_operand(self.span());
        let joined_value = moved_in.and_then(|moved_in| moved_in.joined_value);
        let right_expression = self.right_expression();
        let right = format_with(|f| {
            // A lambda needs the layout inside its `write`, as an operand does,
            // so the span-keyed context slot hands it across that frame.
            match right_expression.as_deref() {
                Some(lambda @ Expression::Lambda(_)) => {
                    f.context_mut().set_assignment_layout(lambda.span(), layout);
                }
                Some(right) => set_operands_layout(right, layout, f),
                None => {}
            }
            self.write_right(f);
        });
        let right = format_with(|f| write_closing_brackets_group(&right, brackets, f));
        let right = format_with(|f| match (moved_in, layout, &right_expression) {
            (Some(moved_in), AssignmentLikeLayout::FirstThatFits(line), Some(value)) => {
                let (span, assignment_line) = (value.span(), Some(line));
                let moved_in = MovedInOperand { span, assignment_line, ..moved_in };
                write_moved_in_operand(value, &right, moved_in, f);
            }
            _ => right.fmt(f),
        });
        // A lambda whose body takes the layouts too tries each of them with the
        // lambda on the operator's line, then on the next line.
        let nests_layouts = matches!(
            right_expression.as_deref(),
            Some(Expression::Lambda(lambda)) if body_takes_layouts(lambda, f)
        );

        let write_layout = |right: &dyn Format<'a, JavaFormatContext<'a>>,
                            f: &mut JavaFormatter<'_, 'a>| {
            match layout {
                AssignmentLikeLayout::FirstThatFits(group_id) => {
                    let line_break = |mode| layouts_line_break(group_id, nests_layouts, mode);
                    let line_break = format_with(|f| match joined_value {
                        Some(id) => write!(
                            f,
                            [
                                if_group_breaks(&line_break(GroupMode::MeasureFlat))
                                    .with_group_id(Some(id)),
                                if_group_fits_on_line(&line_break(GroupMode::Flat))
                                    .with_group_id(Some(id)),
                            ]
                        ),
                        None => line_break(GroupMode::Flat).fmt(f),
                    });
                    write!(
                        f,
                        [
                            line_break,
                            line_suffix_boundary(),
                            indent_if_group_breaks(&right, group_id)
                        ]
                    );
                }
                AssignmentLikeLayout::BreakAfterOperator => {
                    // Ungrouped, the break follows the enclosing group, expanded by the line comment.
                    if has_line_comment_on_operator_line {
                        soft_line_indent_or_space(&right).fmt(f);
                    } else {
                        group(&soft_line_indent_or_space(&right)).fmt(f);
                    }
                }
                AssignmentLikeLayout::NeverBreakAfterOperator => {
                    write!(f, [space(), right]);
                }
            }
        };

        if keeps_operator_line {
            // The operator starts the next line with the comments after it, and the
            // right side follows them.
            let rest = format_once(|f| {
                write!(f, [hard_line_break(), self.operator()]);
                FormatTrailingComments::Comments(operator_line_run).fmt(f);
                if has_line_comment_on_operator_line {
                    write!(f, [hard_line_break(), right]);
                } else {
                    write_layout(&right, f);
                }
            });
            write!(f, [group(&left), wrapped_indent(false, &rest)]);
            return;
        }

        let wrapped = self.left_wraps_line(f);
        let rest = format_once(|f| {
            self.write_operator(f);
            if let Some(comment_break) = comment_break {
                // Once the group breaks, the right side follows the comments on their line;
                // otherwise it takes the layout's break after them.
                let right = (&right).memoized();
                comments_before_break(
                    comment_break,
                    false,
                    &FormatTrailingComments::Inline(operator_line_run),
                    &format_args!(space(), right),
                    &format_with(|f| write_layout(&right, f)),
                )
                .fmt(f);
            } else {
                FormatTrailingComments::Comments(operator_line_run).fmt(f);
                write_layout(&right, f);
            }
        });
        // Where the code after the value's brackets chooses among layouts, the
        // left side breaks only after the line does so after the operator.
        let left_mode =
            if joined_value.is_some() { GroupMode::MeasureFlat } else { GroupMode::Flat };
        let inner_content = format_once(|f| {
            write!(f, [group(&left).with_mode(left_mode)]);
            format_on_wrapped_line(wrapped, &rest, f);
        });
        write!(f, [group(&inner_content)]);
    }
}
