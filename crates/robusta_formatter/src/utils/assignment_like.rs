// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/crates/oxc_formatter/src/utils/assignment_like.rs

use std::iter;

use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::prelude::*;
use crate::formatter::separated::format_empty_parentheses;
use crate::formatter::trivia::{
    FormatTrailingComments, documentation_comment_ends_line, format_trailing_comments,
    is_alignable_block_comment,
};
use crate::print::array_dimension::{
    array_type_dimensions_wrap_line, format_array_type_dimensions,
    format_array_type_dimensions_with_indent,
};
use crate::print::text_block::breaks_before_text_block;
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::member_chain::MemberChain;
use crate::utils::statement_body::{
    format_on_wrapped_line_with_indent, write_comments_before_opener,
};
use robusta_ast::{
    AnnotationInterfaceElementDeclaration, AssignmentExpression, AssignmentTarget, Comment,
    ElementValuePair, Expression, IdentifierReference, VariableDeclarator,
};
use robusta_formatter_core::{FormatElements, format_args, text_width, write};
use robusta_span::{GetSpan, Span};

#[derive(Clone, Copy)]
pub enum AssignmentLike<'a, 'b> {
    VariableDeclarator(&'b AstNode<'b, 'a, VariableDeclarator<'a>>),
    AssignmentExpression(&'b AstNode<'b, 'a, AssignmentExpression<'a>>),
    ElementValuePair(&'b AstNode<'b, 'a, ElementValuePair<'a>>),
    AnnotationInterfaceElementDeclaration(
        &'b AstNode<'b, 'a, AnnotationInterfaceElementDeclaration<'a>>,
    ),
}

/// How an assignment-like breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignmentLikeLayout {
    /// First break the right-hand side, then after the operator.
    Fluid,
    /// First break after the operator, then the right-hand side on its own line.
    BreakAfterOperator,
    /// Break only inside the right-hand side.
    NeverBreakAfterOperator,
    /// A link inside an assignment chain, such as `b` in `a = b = c = 0`.
    Chain,
    /// The value that ends an assignment chain, such as `0` in `a = b = c = 0`.
    ChainTail,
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
            // The element prints its modifiers and type.
            Self::AnnotationInterfaceElementDeclaration(element) => {
                let name_end = element.name.span.end;
                format_content_without_comments_after(&element.name(), name_end, f);
                // Otherwise the parentheses print the comments after their `(`.
                let before_paren = f.comments().comments_before_character(name_end, b'(');
                if !documentation_comment_ends_line(before_paren) {
                    write_comments_before_opener(name_end, b'(', f);
                }
                let open_end = f.comments().position_after_character(name_end, b'(');
                let close_end = f.comments().position_after_character(open_end, b')');
                format_empty_parentheses(f, Span::new(open_end, close_end));
                let dimensions = element.post_paren_dimensions();
                format_array_type_dimensions_with_indent(f, close_end, &dimensions, false, true);
                false
            }
        }
    }

    /// The comments before the operator that stay on the left side. An element's `)` or `]`
    /// has no node, so its trailing pass runs here, stopping at `default`.
    fn write_left_trailing_comments(&self, f: &mut JavaFormatter<'_, 'a>) {
        let left_end = self.left_end(f);
        if let Self::AnnotationInterfaceElementDeclaration(element) = self {
            format_trailing_comments(element.span, Span::empty(left_end), self.right_start())
                .fmt(f);
        } else {
            let comments = left_trailing_comments(left_end, b'=', f);
            // A multi-line block ending the line moves to its own line above the right side.
            if !comments.last().is_some_and(|comment| {
                comment.is_multiline_block() && comment.followed_by_newline()
            }) {
                FormatTrailingComments::Comments(comments).fmt(f);
            }
        }
    }

    /// Whether the operator keeps its line after the comments that end the left
    /// side's line: in front of a line comment among them, it would bring the
    /// comments after it onto that line when a line comment ends the operator's
    /// line. Block comments that end it lead the right side instead, as after
    /// any line comment the left side's line ends with.
    fn keeps_operator_line(&self, operator_end: u32, f: &JavaFormatter<'_, 'a>) -> bool {
        let left_end = self.left_end(f);
        // `default` starts with the first `d` after the left side, and every
        // assignment operator ends with its only `=`.
        let operator =
            if let Self::AnnotationInterfaceElementDeclaration(_) = self { b'd' } else { b'=' };
        let last_before_operator = left_trailing_comments(left_end, operator, f)
            .iter()
            .rfind(|comment| comment.span.end < operator_end);
        // The line comment must be the last before the operator: one on a line
        // of its own after it would stay between them.
        last_before_operator.is_some_and(Comment::is_line)
            && f.comments().comments_before_character(left_end, operator).last()
                == last_before_operator
            && f.comments()
                .comments_trailing_on_line_after(operator_end)
                .last()
                .is_some_and(Comment::is_line)
    }

    fn operator(&self) -> &'static str {
        match self {
            Self::AssignmentExpression(assignment) => assignment.op.as_str(),
            Self::AnnotationInterfaceElementDeclaration(_) => "default",
            _ => "=",
        }
    }

    fn write_operator(&self, f: &mut JavaFormatter<'_, 'a>) {
        write!(f, [space(), self.operator()]);
    }

    /// End of the left-hand side, before the operator and any comments around it.
    pub fn left_end(&self, f: &JavaFormatter<'_, 'a>) -> u32 {
        match self {
            Self::VariableDeclarator(declarator) => declarator
                .dims
                .last()
                .map_or(declarator.name.span.end, |dimension| dimension.span.end),
            Self::AssignmentExpression(assignment) => assignment.target.span().end,
            Self::ElementValuePair(pair) => pair.name.span.end,
            Self::AnnotationInterfaceElementDeclaration(element) => {
                element.post_paren_dimensions.last().map_or_else(
                    || f.comments().position_after_character(element.name.span.end, b')'),
                    |dimension| dimension.span.end,
                )
            }
        }
    }

    /// Whether a comment that ends its line comes before the `[` of one of the
    /// left side's dimensions, so the operator and the right side continue a
    /// wrapped line.
    fn left_wraps_line(&self, f: &JavaFormatter<'_, 'a>) -> bool {
        match self {
            Self::VariableDeclarator(declarator) => {
                array_type_dimensions_wrap_line(f, declarator.name.span.end, &declarator.dims)
            }
            Self::AnnotationInterfaceElementDeclaration(element) => {
                let comments = f.comments();
                let open_end = comments.position_after_character(element.name.span.end, b'(');
                let close_end = comments.position_after_character(open_end, b')');
                array_type_dimensions_wrap_line(f, close_end, &element.post_paren_dimensions)
            }
            _ => false,
        }
    }

    fn operator_end(&self, f: &JavaFormatter<'_, 'a>) -> u32 {
        let left_end = self.left_end(f);
        // `default` ends with its only `t`, and every assignment operator with
        // its only `=`.
        let last =
            if let Self::AnnotationInterfaceElementDeclaration(_) = self { b't' } else { b'=' };
        f.comments().position_after_character(left_end, last)
    }

    fn has_only_left_hand_side(&self) -> bool {
        match self {
            Self::VariableDeclarator(declarator) => declarator.init.is_none(),
            Self::AnnotationInterfaceElementDeclaration(element) => element.default_value.is_none(),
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
        let has_riding_comment = comments.printed_line_comment_after(self.left_end(f)).is_some();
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
            Self::AnnotationInterfaceElementDeclaration(element) => {
                element
                    .default_value()
                    .expect("only the left side is written without a default")
                    .fmt(f);
            }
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
        if let Some(layout) = self.chain_formatting_layout(right_shape) {
            return layout;
        }

        let leading = self.leading_after_operator_line(f);
        if has_line_comment_on_operator_line
            || leading.iter().any(|&comment| is_alignable_block_comment(comment, f))
            || self.should_break_after_operator(right, is_left_short, f)
        {
            return AssignmentLikeLayout::BreakAfterOperator;
        }

        if !left_may_break
            && (is_left_short
                || matches!(
                    right_shape,
                    Some(
                        Expression::BooleanLiteral(_)
                            | Expression::IntLiteral(_)
                            | Expression::FloatLiteral(_)
                    )
                ))
        {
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
            Self::AnnotationInterfaceElementDeclaration(element) => {
                element.default_value.as_ref().map_or(element.span.end, |value| value.span().start)
            }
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
            Self::AnnotationInterfaceElementDeclaration(element) => {
                element.default_value().and_then(|value| value.as_expression())
            }
        }
    }

    /// The layout of an assignment inside a chain of at least three, such as `b = c = 0` in `a = b = c = 0`.
    fn chain_formatting_layout(
        &self,
        right_shape: Option<&Expression<'a>>,
    ) -> Option<AssignmentLikeLayout> {
        let right_is_tail = !matches!(right_shape, Some(Expression::Assignment(_)));
        let Self::AssignmentExpression(assignment) = self else {
            return None;
        };
        // Two assignments are not a chain: `a = b = 0;`, `int a = b = 0;`, and `() -> a = b = 0`.
        let upper_chain_is_eligible = match assignment.parent() {
            AstNodes::VariableDeclarator(_) => !right_is_tail,
            AstNodes::AssignmentExpression(parent) => {
                !right_is_tail
                    || !matches!(
                        parent.parent(),
                        AstNodes::LambdaExpression(_) | AstNodes::ExpressionStatement(_)
                    )
            }
            _ => false,
        };

        upper_chain_is_eligible.then_some(match right_shape {
            Some(Expression::Lambda(lambda))
                if matches!(lambda.get_expression(), Some(Expression::Lambda(_))) =>
            {
                AssignmentLikeLayout::ChainTailLambda
            }
            _ if right_is_tail => AssignmentLikeLayout::ChainTail,
            _ => AssignmentLikeLayout::Chain,
        })
    }

    /// Checks if the current assignment is eligible for [AssignmentLikeLayout::BreakAfterOperator]
    fn should_break_after_operator(
        &self,
        right: Option<AstNode<'_, 'a, Expression<'a>>>,
        is_left_short: bool,
        f: &JavaFormatter<'_, 'a>,
    ) -> bool {
        // Only a comment followed by a newline forces the break.
        if self.leading_after_operator_line(f).iter().any(Comment::followed_by_newline) {
            return true;
        }
        right.is_some_and(|right| should_break_after_operator(right, is_left_short, f))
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
    if breaks_before_text_block(right.inner(), f) {
        return true;
    }
    match right.inner() {
        // head is a long chain, meaning that right -> right are both assignment expressions
        Expression::Assignment(assignment) => {
            matches!(assignment.value, Expression::Assignment(_))
        }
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
        let view_limit = f.comments().limit_comments_up_to(operator_end);
        let mut is_left_short = false;
        let formatted_left = f.format_to_vec(|f| {
            is_left_short = self.write_left(f);
            self.write_left_trailing_comments(f);
        });
        f.comments().restore_view_limit(view_limit);
        let left_may_break = formatted_left.may_directly_break();
        let left_end = self.left_end(f);
        let riding_comment = f.comments().printed_line_comment_after(left_end);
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
                                    && next.span.start >= operator_end
                                    && next.span.end <= self.right_start()
                            })
                    });
        let layout =
            self.layout(is_left_short, left_may_break, has_line_comment_on_operator_line, f);
        // Block comments on the operator's line stay there while it fits; this group breaks before
        // them when it does not.
        let comment_break = operator_line_run
            .last()
            .is_some_and(Comment::is_block)
            .then(|| f.state().group_id("operator_line_comments"));

        let left = format_once(move |f| {
            for element in formatted_left {
                f.write_element(element);
            }
        });
        let right = format_with(|f| {
            // A lambda chain needs the layout inside its `write`, which is
            // reached through the generated `fmt`, so the span-keyed context
            // slot hands it across that frame.
            if let Some(Expression::Lambda(lambda)) = self.right_expression().as_deref() {
                f.context_mut().set_lambda_assignment_layout(lambda.span, layout, comment_break);
            }
            self.write_right(f);
        });

        let write_layout = |right: &dyn Format<'a, JavaFormatContext<'a>>,
                            f: &mut JavaFormatter<'_, 'a>| {
            match layout {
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
                AssignmentLikeLayout::Chain => {
                    write!(f, [soft_line_break_or_space(), right]);
                }
                AssignmentLikeLayout::ChainTail => {
                    write!(f, [soft_line_indent_or_space(&right)]);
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
                write!(f, [group(&indent(&soft_line_break())).with_group_id(Some(comment_break))]);
                FormatTrailingComments::Inline(operator_line_run).fmt(f);
                let right = (&right).memoized();
                write!(
                    f,
                    [
                        if_group_breaks(&indent(&format_args!(space(), right)))
                            .with_group_id(Some(comment_break)),
                        if_group_fits_on_line(&format_with(|f| write_layout(&right, f)))
                            .with_group_id(Some(comment_break))
                    ]
                );
            } else {
                FormatTrailingComments::Comments(operator_line_run).fmt(f);
                write_layout(&right, f);
            }
        });
        let inner_content = format_once(|f| {
            write!(f, [group(&left)]);
            // After an annotation interface element's `()`, as after a method's, the
            // wrapped line is indented twice.
            let double = matches!(self, Self::AnnotationInterfaceElementDeclaration(_));
            format_on_wrapped_line_with_indent(wrapped, double, &rest, f);
        });

        match layout {
            // Layouts that don't need enclosing group
            AssignmentLikeLayout::Chain | AssignmentLikeLayout::ChainTail => {
                inner_content.fmt(f);
            }
            _ => {
                write!(f, [group(&inner_content)]);
            }
        }
    }
}
