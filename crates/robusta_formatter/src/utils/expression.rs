use robusta_ast::{AssignmentTarget, Comment, Expression};
use robusta_span::{GetSpan, Span};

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

/// Whether a comment sits inside the expression at `outer`, before or after
/// the expression at `inner` that it wraps.
pub fn has_comment_around(outer: Span, inner: Span, f: &JavaFormatter<'_, '_>) -> bool {
    f.comments().has_comment_in_span(Span::new(outer.start, inner.start))
        || f.comments().has_comment_in_span(Span::new(inner.end, outer.end))
}

/// The comments carried behind a postfix operator when it moves to its operand.
pub fn moved_postfix_comments<'a>(
    target_end: u32,
    end: u32,
    f: &JavaFormatter<'_, 'a>,
) -> impl Iterator<Item = &'a Comment> {
    f.comments()
        .all_comments_in_range(target_end, end)
        .skip_while(|comment| !comment.preceded_by_newline() && !comment.is_line())
}

/// Bounds an expression before comments that its enclosing syntax prints
/// behind the final postfix operator. Where a declaration can follow, the
/// enclosing syntax keeps documentation comments before its terminator.
/// `before_terminator` starts at the expression's end and includes any `;`
/// the caller prints. It is empty when the caller handles another separator.
pub fn end_before_postfix_comment(
    expression: &Expression<'_>,
    before_terminator: Span,
    keep_documentation: bool,
    f: &JavaFormatter<'_, '_>,
) -> u32 {
    let end = before_terminator.start;
    let Expression::Update(update) = rightmost(expression) else { return end };
    let comments = f.comments();
    let Some(last) = comments.comments_before(end).last() else { return end };
    let target_end = update.target.span().end;
    if update.prefix || last.span.start < target_end || postfix_operator_keeps_line(update, f) {
        return end;
    }
    let mut moved = moved_postfix_comments(target_end, end, f);
    if let Some(first) = moved.next() {
        // A standalone update can leave the comments before its operator.
        // The semicolon printer owns a moved own-line block, or the whole
        // run when another own-line comment keeps the semicolon in place.
        let at_semicolon = end < before_terminator.end
            && first.preceded_by_newline()
            && (keep_documentation || !matches!(expression, Expression::Update(_)))
            && (first.is_block()
                || comments
                    .comments_in_range(end, before_terminator.end)
                    .iter()
                    .any(Comment::preceded_by_newline));
        if at_semicolon
            || keep_documentation
                && (first.is_documentation() || moved.any(Comment::is_documentation))
        {
            return first.span.start;
        }
    }
    if last.is_line() && comments.end_of_line_comments_after(target_end).last() == Some(last) {
        last.span.start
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
