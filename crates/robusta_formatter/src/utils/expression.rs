use robusta_ast::{AssignmentTarget, Expression};
use robusta_span::GetSpan;

use crate::{
    formatter::prelude::{JavaFormatter, JavaFormatterExt},
    print::postfix_operator_keeps_line,
};

/// The expression that starts `expression`, such as `a` in `a.b()`, `a + b`,
/// `a ? b : c`, or `(a)`, whose parentheses stay on its first token, or
/// `expression` itself when it starts with its own token or the name it changes.
pub fn leftmost<'e, 'a>(mut expression: &'e Expression<'a>) -> &'e Expression<'a> {
    loop {
        expression = match expression {
            Expression::Parenthesized(parenthesized) => &parenthesized.expression,
            Expression::FieldAccess(access) => &access.target,
            Expression::ArrayAccess(access) => &access.array,
            Expression::MethodCall(call) => match call.target() {
                Some(target) => target,
                None => return expression,
            },
            Expression::MethodReference(reference) => match reference.target.as_expression() {
                Some(target) => target,
                None => return expression,
            },
            Expression::QualifiedClassInstanceCreation(creation) => &creation.qualifier,
            Expression::Update(update) if !update.prefix => match target_start(&update.target) {
                Some(start) => start,
                None => return expression,
            },
            Expression::Binary(binary) => &binary.lhs,
            Expression::Instanceof(instanceof) => &instanceof.operand,
            Expression::Assignment(assignment) => match target_start(&assignment.target) {
                Some(start) => start,
                None => return expression,
            },
            Expression::Conditional(conditional) => &conditional.condition,
            _ => return expression,
        };
    }
}

/// The expression that ends `expression`, such as `b` in `-b`, `a + b`,
/// `a ? c : b`, or `() -> b`, or `expression` itself when it ends with its own
/// token.
fn rightmost<'e, 'a>(mut expression: &'e Expression<'a>) -> &'e Expression<'a> {
    loop {
        expression = match expression {
            Expression::Unary(unary) => &unary.operand,
            Expression::Cast(cast) => &cast.operand,
            Expression::Binary(binary) => &binary.rhs,
            Expression::Assignment(assignment) => &assignment.value,
            Expression::Conditional(conditional) => &conditional.when_false,
            Expression::Lambda(lambda) => match lambda.body.as_expression() {
                Some(body) => body,
                None => return expression,
            },
            _ => return expression,
        };
    }
}

/// Bounds an expression before a line comment that moves behind its final
/// postfix operator, so the enclosing syntax prints it as a trailing comment.
pub fn end_before_postfix_comment(
    expression: &Expression<'_>,
    end: u32,
    f: &JavaFormatter<'_, '_>,
) -> u32 {
    if let Expression::Update(update) = rightmost(expression)
        && !update.prefix
        && let Some(comment) = f.comments().comments_before(end).last()
        && comment.is_line()
        && f.comments().end_of_line_comments_after(update.target.span().end).last() == Some(comment)
        && !postfix_operator_keeps_line(update, f)
    {
        comment.span.start
    } else {
        end
    }
}

/// The expression that starts `target`, or `None` when `target` is a name.
fn target_start<'e, 'a>(target: &'e AssignmentTarget<'a>) -> Option<&'e Expression<'a>> {
    match target {
        AssignmentTarget::FieldAccess(access) => Some(&access.target),
        AssignmentTarget::ArrayAccess(access) => Some(&access.array),
        AssignmentTarget::Parenthesized(parenthesized) => Some(&parenthesized.expression),
        AssignmentTarget::Identifier(_) => None,
    }
}
