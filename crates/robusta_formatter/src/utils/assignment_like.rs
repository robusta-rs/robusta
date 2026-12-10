// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/crates/oxc_formatter/src/utils/assignment_like.rs

use std::iter;

use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::formatter::trivia::{
    FormatTrailingComments, comments_before_break, is_alignable_block_comment,
};
use crate::print::array_dimension::{
    array_type_dimensions_wrap_line, format_array_type_dimensions,
};
use crate::print::lambda_expression::body_takes_layouts;
use crate::print::text_block::breaks_before_text_block;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::member_chain::MemberChain;
use crate::utils::statement_body::format_on_wrapped_line;
use robusta_ast::{
    AssignmentExpression, AssignmentTarget, Comment, ElementValuePair, Expression,
    IdentifierReference, VariableDeclarator,
};
use robusta_formatter_core::{FormatElements, GroupId, format_args, text_width, write};
use robusta_span::GetSpan;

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
    /// First break the right-hand side, then after the operator.
    Fluid,
    /// First break after the operator, then the right-hand side on its own line.
    BreakAfterOperator,
    /// Break only inside the right-hand side.
    NeverBreakAfterOperator,
    /// A lambda chain that ends an assignment chain, such as `x -> y -> 0` in
    /// `a = b = x -> y -> 0`. Its signatures break before its body.
    ChainTailLambda,
}

/// The minimum number of overlapping characters between left and right hand side
const MIN_OVERLAP_FOR_BREAK: u8 = 3;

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

impl<'a, 'b> AssignmentLike<'a, 'b> {
    /// Writes the left side without the comments before the operator, and returns whether it is short.
    fn write_left(&self, f: &mut JavaFormatter<'_, 'a>) -> bool {
        match self {
            Self::VariableDeclarator(declarator) => {
                let name_end = declarator.name.span.end;
                if declarator.init.is_some() || !declarator.dims.is_empty() {
                    format_content_without_comments_after(&declarator.name(), name_end, f);
                } else {
                    declarator.name().fmt(f);
                }
                format_array_type_dimensions(f, name_end, &declarator.dims());
                false
            }
            Self::AssignmentExpression(assignment) => {
                let target_end = assignment.target.span().end;
                format_content_without_comments_after(&assignment.target(), target_end, f);
                false
            }
            Self::ElementValuePair(pair) => {
                let name = pair.name();
                format_content_without_comments_after(&name, name.span.end, f);
                let text_width_for_break =
                    u32::from(f.options().indent_width.value() + MIN_OVERLAP_FOR_BREAK);
                text_width(name.name, f.options().indent_width) < text_width_for_break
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

    fn operator_end(&self, f: &JavaFormatter<'_, 'a>) -> u32 {
        // Every assignment operator ends with its only `=`.
        f.comments().position_after_character(self.left_end(), b'=')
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

    /// The right side's leading comments that the operator's line does not take.
    fn leading_after_operator_line(&self, f: &JavaFormatter<'_, 'a>) -> &'a [Comment] {
        let run = self.operator_line_run(self.operator_end(f), f).len();
        &f.comments().comments_before(self.right_start())[run..]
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

    /// Returns the layout variant for an assignment like depending on right expression and left part length
    /// [Prettier applies]: <https://github.com/prettier/prettier/blob/main/src/language-js/print/assignment.js>
    fn layout(
        &self,
        is_left_short: bool,
        left_may_break: bool,
        has_line_comment_on_operator_line: bool,
        f: &JavaFormatter<'_, 'a>,
    ) -> AssignmentLikeLayout {
        let right = self.right_expression();
        let right_shape = right.map(|right| right.inner());
        if self.is_chain_tail_lambda(right_shape) {
            return AssignmentLikeLayout::ChainTailLambda;
        }

        let leading = self.leading_after_operator_line(f);
        if has_line_comment_on_operator_line || starts_next_line(leading, right.as_deref(), f) {
            return AssignmentLikeLayout::BreakAfterOperator;
        }
        if !self.has_kind_layout(right_shape) {
            return AssignmentLikeLayout::FirstThatFits(f.state().group_id("assignment_like"));
        }
        if right.is_some_and(|right| should_break_after_operator(right, is_left_short, f)) {
            return AssignmentLikeLayout::BreakAfterOperator;
        }

        if !left_may_break && (is_left_short || stays_after_operator(right_shape)) {
            return AssignmentLikeLayout::NeverBreakAfterOperator;
        }

        AssignmentLikeLayout::Fluid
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

    /// Whether the right side keeps a layout chosen by its kind rather than
    /// [AssignmentLikeLayout::FirstThatFits]: an annotation's value, or a
    /// lambda whose body is a lambda.
    fn has_kind_layout(&self, right_shape: Option<&Expression<'a>>) -> bool {
        matches!(self, Self::ElementValuePair(_))
            || matches!(
                right_shape,
                Some(Expression::Lambda(lambda))
                    if matches!(lambda.get_expression(), Some(Expression::Lambda(_)))
            )
    }

    /// Whether the right side is a lambda chain that ends an assignment
    /// chain, such as `x -> y -> 0` in `a = b = x -> y -> 0`.
    fn is_chain_tail_lambda(&self, right_shape: Option<&Expression<'a>>) -> bool {
        let Self::AssignmentExpression(assignment) = self else {
            return false;
        };
        // Two assignments are not a chain: `a = b = 0;`, `int a = b = 0;`, and `() -> a = b = 0`.
        let is_chain_tail = match assignment.parent() {
            AstNodes::AssignmentExpression(parent) => !matches!(
                parent.parent(),
                AstNodes::LambdaExpression(_) | AstNodes::ExpressionStatement(_)
            ),
            _ => false,
        };
        is_chain_tail
            && matches!(
                right_shape,
                Some(Expression::Lambda(lambda))
                    if matches!(lambda.get_expression(), Some(Expression::Lambda(_)))
            )
    }
}

/// Whether `right` stays on the operator's line after a left side that
/// cannot break, as a number or `boolean` literal does.
pub fn stays_after_operator(right: Option<&Expression<'_>>) -> bool {
    matches!(
        right,
        Some(
            Expression::BooleanLiteral(_) | Expression::IntLiteral(_) | Expression::FloatLiteral(_)
        )
    )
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

/// The line break after an operator, in the group `group_id`, before code that
/// takes the first of the layouts of an assignment's right side that fits.
/// The code follows in `indent_if_group_breaks` with the same id. With
/// `nests_layouts`, the code is a lambda whose body takes the layouts after its
/// `->`, each tried with the lambda on the operator's line and then on the
/// next line.
pub fn layouts_line_break<'a>(
    group_id: GroupId,
    nests_layouts: bool,
) -> impl Format<'a, JavaFormatContext<'a>> {
    format_with(move |f| {
        group(&indent(&soft_line_break_or_space()))
            .with_group_id(Some(group_id))
            .tries_layouts()
            .nests_layouts(nests_layouts)
            .fmt(f);
    })
}

/// Hands `layout` to the binary expression that `code` is, or that is the
/// test of the conditional `code` is. It needs the layout inside its `write`,
/// which is reached through the generated `fmt`, so the span-keyed context
/// slot hands it across that frame.
pub fn set_operands_layout(
    code: &Expression<'_>,
    layout: AssignmentLikeLayout,
    comment_break: Option<GroupId>,
    f: &mut JavaFormatter<'_, '_>,
) {
    let operands = match code {
        Expression::Conditional(conditional) => &conditional.condition,
        code => code,
    };
    if matches!(operands, Expression::Binary(_) | Expression::Instanceof(_)) {
        f.context_mut().set_assignment_layout(operands.span(), layout, comment_break);
    }
}

/// Checks if the function is entitled to be printed with layout [AssignmentLikeLayout::BreakAfterOperator]
///
/// Based on <https://github.com/prettier/prettier/blob/0273e33fc691e28e4ab3f3c8ee86918b65cf823d/src/language-js/print/assignment.js#L196-L264>
fn should_break_after_operator<'a>(
    right: AstNode<'_, 'a, Expression<'a>>,
    is_left_short: bool,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    match right.inner() {
        // `&&` and `||` never inline their right side, as no Java operand is an object literal.
        Expression::Binary(_) | Expression::Instanceof(_) => true,
        Expression::Conditional(conditional) => {
            matches!(conditional.condition, Expression::Binary(_) | Expression::Instanceof(_))
        }
        _ if is_left_short => false,
        _ => {
            let inner = innermost_expression(right, f);
            matches!(inner.inner(), Expression::StringLiteral(literal) if !literal.is_text_block())
                || is_poorly_breakable_member_or_call_chain(inner, f)
        }
    }
}

/// Traverses nested prefix operators, casts included, to find the innermost operand.
///
/// Example: `!(int) value` returns `value`. A prefix `++` or `--` changes a
/// variable rather than an expression, so [is_poorly_breakable_member_or_call_chain]
/// walks into it instead.
fn innermost_expression<'b, 'a>(
    mut expression: AstNode<'b, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> AstNode<'b, 'a, Expression<'a>>
where
    'a: 'b,
{
    let allocator = f.allocator();
    loop {
        expression = match expression.inner() {
            Expression::Unary(_) => expression.as_unary().unwrap().in_arena(allocator).operand(),
            Expression::Cast(_) => expression.as_cast().unwrap().in_arena(allocator).operand(),
            _ => return expression,
        };
    }
}

/// A chain that has no calls at all or all of whose calls have no arguments
/// or have only one which [is_short_argument], except for member call chains
/// [Prettier applies]: <https://github.com/prettier/prettier/blob/a043ac0d733c4d53f980aa73807a63fc914f23bd/src/language-js/print/assignment.js#L329>
///
/// `expression` is the innermost expression of the right side, see [innermost_expression].
fn is_poorly_breakable_member_or_call_chain<'a>(
    expression: AstNode<'_, 'a, Expression<'a>>,
    f: &JavaFormatter<'_, 'a>,
) -> bool {
    let allocator = f.allocator();
    // The member accesses after the last call print around its chain.
    let mut expression = expression;
    let mut is_member_access = false;
    loop {
        expression = match expression.inner() {
            Expression::FieldAccess(_) => {
                expression.as_field_access().unwrap().in_arena(allocator).target()
            }
            Expression::ArrayAccess(_) => {
                expression.as_array_access().unwrap().in_arena(allocator).array()
            }
            // `a.b::c` is a member access on `a.b`, unless its target is a type.
            Expression::MethodReference(_) => {
                let reference = expression.as_method_reference().unwrap().in_arena(allocator);
                let Some(target) = reference.target().as_expression() else { break };
                target
            }
            // `++a.b` is a prefix operator on the member access `a.b`.
            Expression::Update(update) if update.prefix => {
                let target = expression.as_update().unwrap().in_arena(allocator).target();
                if let Some(access) = target.as_field_access() {
                    access.in_arena(allocator).target()
                } else if let Some(access) = target.as_array_access() {
                    access.in_arena(allocator).array()
                } else {
                    break;
                }
            }
            _ => break,
        };
        is_member_access = true;
    }
    let call = match expression.inner() {
        Expression::MethodCall(call) if call.member().is_some() => {
            expression.as_method_call().unwrap().in_arena(allocator)
        }
        // `f(a)` calls an identifier, so it is a chain with a simple head.
        Expression::MethodCall(call) => {
            return !f.comments().has_comment_in_span(call.span) && !is_breakable_call(call, f);
        }
        Expression::Identifier(_) | Expression::This(_) => return is_member_access,
        // `A.class` and `A.this` read as member accesses on an identifier.
        Expression::ClassLiteral(_) | Expression::QualifiedThis(_) => return true,
        _ => return false,
    };
    let chain = MemberChain::new(f, call);

    // Only chains with simple head are poorly breakable. The member accesses
    // that join the head do not make it less simple.
    let head = iter::successors(Some(chain.head()), |head| match head {
        Expression::FieldAccess(access) => Some(&access.target),
        Expression::ArrayAccess(access) => Some(&access.array),
        _ => None,
    })
    .last();
    if !matches!(
        head,
        Some(
            Expression::Identifier(_)
                | Expression::This(_)
                | Expression::QualifiedThis(_)
                | Expression::ClassLiteral(_)
                | Expression::MethodCall(_)
        )
    ) {
        return false;
    }

    let mut calls = chain.calls().peekable();
    let Some(first_call) = calls.peek() else {
        return true;
    };

    if f.comments().has_comment_in_span(first_call.span) {
        return false;
    }

    calls.all(|call| !is_breakable_call(call, f)) && !chain.is_breakable()
}

/// A call with more than one argument or type argument, or one argument that is not short.
fn is_breakable_call(call: &robusta_ast::MethodCall<'_>, f: &JavaFormatter<'_, '_>) -> bool {
    let threshold = f.options().line_width.value() / 4;
    let is_breakable_call = match call.args.len() {
        0 => false,
        1 => !is_short_argument(&call.args[0], threshold, f),
        _ => true,
    };
    // A single Java type argument is never complex: it has no union, intersection, or object type.
    is_breakable_call || call.type_args().len() > 1
}

/// This function checks if [`Expression`] is short
/// We need it to decide if a call with the argument is breakable or not
/// If the argument is short the function call isn't breakable
/// [Prettier applies]: <https://github.com/prettier/prettier/blob/0273e33fc691e28e4ab3f3c8ee86918b65cf823d/src/language-js/utils/index.js#L433-L484>
fn is_short_argument(argument: &Expression<'_>, threshold: u16, f: &JavaFormatter<'_, '_>) -> bool {
    let is_short_name = |name: &IdentifierReference<'_>| {
        text_width(name.name, f.options().indent_width) <= u32::from(threshold)
    };
    match argument {
        Expression::Identifier(name) => is_short_name(name),
        Expression::Unary(unary) => is_short_argument(&unary.operand, threshold, f),
        // A prefix operator's operand decides, so `++i` is as short as `-i`.
        Expression::Update(update) => {
            update.prefix
                && matches!(&update.target, AssignmentTarget::Identifier(name) if is_short_name(name))
        }
        Expression::MethodCall(call) => {
            call.member().is_none()
                && call.args.is_empty()
                && text_width(call.name(), f.options().indent_width)
                    <= u32::from(threshold.saturating_sub(2))
        }
        Expression::StringLiteral(literal) => {
            let source = literal.span.source_text(f.source_text().as_str());
            text_width(source, f.options().indent_width) <= u32::from(threshold)
                && !source.contains('\n')
        }
        Expression::This(_)
        | Expression::NullLiteral(_)
        | Expression::IntLiteral(_)
        | Expression::FloatLiteral(_)
        | Expression::CharLiteral(_)
        | Expression::BooleanLiteral(_) => true,
        _ => false,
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
        let operator_end = self.operator_end(f);
        let keeps_operator_line = self.keeps_operator_line(operator_end, f);
        let view_limit = f.context_mut().comments_mut().limit_comments_up_to(operator_end);
        let mut is_left_short = false;
        let formatted_left = f.format_to_vec(|f| {
            is_left_short = self.write_left(f);
            self.write_left_trailing_comments(f);
        });
        f.context_mut().comments_mut().restore_view_limit(view_limit);
        let left_may_break = formatted_left.may_directly_break();
        let left_end = self.left_end();
        let riding_comment = self.riding_comment(f);
        let operator_line_run = self.operator_line_run(operator_end, f);
        // A line comment on the operator's line, before it (printed by the left side) or after
        // it (the run): the pending `line_suffix` must be followed by the break.
        // Kept on its own line, the operator's line holds only the comments after it.
        let operator_line_run = if keeps_operator_line {
            f.comments().comments_trailing_on_line_after(operator_end)
        } else {
            operator_line_run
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
        let layout = match self.layout(
            is_left_short,
            left_may_break,
            has_line_comment_on_operator_line,
            f,
        ) {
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
        let right_expression = self.right_expression();
        let right = format_with(|f| {
            // A lambda chain needs the layout inside its `write`, as an operand
            // does, so the span-keyed context slot hands it across that frame.
            match right_expression.as_deref() {
                Some(lambda @ Expression::Lambda(_)) => {
                    f.context_mut().set_assignment_layout(lambda.span(), layout, comment_break);
                }
                Some(right) => set_operands_layout(right, layout, comment_break, f),
                None => {}
            }
            self.write_right(f);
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
                    write!(
                        f,
                        [
                            layouts_line_break(group_id, nests_layouts),
                            line_suffix_boundary(),
                            indent_if_group_breaks(&right, group_id)
                        ]
                    );
                }
                AssignmentLikeLayout::Fluid => {
                    let group_id = f.state().group_id("assignment_like");
                    write!(
                        f,
                        [
                            group(&indent(&soft_line_break_or_space()))
                                .with_group_id(Some(group_id)),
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
                AssignmentLikeLayout::NeverBreakAfterOperator
                | AssignmentLikeLayout::ChainTailLambda => {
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
        let inner_content = format_once(|f| {
            write!(f, [group(&left)]);
            format_on_wrapped_line(wrapped, &rest, f);
        });
        write!(f, [group(&inner_content)]);
    }
}
