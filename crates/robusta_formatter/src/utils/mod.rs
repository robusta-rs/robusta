pub mod assignment_like;
pub mod braced_body;
pub mod conditional;
pub mod expression;
pub mod format_node_without_trailing_comments;
pub mod list_rows;
pub mod member_chain;
pub mod operator_indent;
pub mod small_expression;
pub mod statement_body;

use crate::ast_nodes::AstNodes;
use crate::formatter::prelude::*;
use robusta_span::{GetSpan, Span};

/// Where a keyword the AST keeps no span for ends, including Unicode escapes
/// and ignorable characters in its spelling.
pub fn keyword_end(f: &JavaFormatter<'_, '_>, keyword_start: u32) -> u32 {
    f.source_text().word_end(keyword_start)
}

/// Whether the expression at `span` is what the parentheses of an `if`,
/// `while`, `do`, `switch`, or `synchronized` header hold, or the iterable of
/// an enhanced `for`, where wrapped lines follow dart format.
///
/// Parentheses, prefix operators, casts, and the member accesses after an
/// object add no indent, so `!(a && b)` and the `a.b()` of `a.b().c` count.
pub fn is_header_condition(parent: &AstNodes<'_, '_>, span: Span) -> bool {
    match parent {
        AstNodes::FieldAccess(node) => {
            node.target.span() == span && is_header_condition(parent.parent(), parent.span())
        }
        AstNodes::ArrayAccess(node) => {
            node.array.span() == span && is_header_condition(parent.parent(), parent.span())
        }
        AstNodes::ParenthesizedExpression(_)
        | AstNodes::UnaryExpression(_)
        | AstNodes::CastExpression(_) => is_header_condition(parent.parent(), parent.span()),
        AstNodes::UpdateExpression(update) if update.prefix => {
            is_header_condition(parent.parent(), parent.span())
        }
        _ => header_condition_span(parent) == Some(span),
    }
}

/// Whether the expression at `span` starts the header's condition, possibly
/// as the receiver of a call or the left operand of a binary expression.
pub fn starts_header_condition(mut parent: &AstNodes<'_, '_>, span: Span) -> bool {
    let mut expression = span;
    while !matches!(parent, AstNodes::Dummy) && parent.span().start == span.start {
        expression = parent.span();
        parent = parent.parent();
    }
    header_condition_span(parent) == Some(expression)
}

fn header_condition_span(parent: &AstNodes<'_, '_>) -> Option<Span> {
    let condition = match parent {
        AstNodes::IfStatement(node) => &node.condition,
        AstNodes::WhileStatement(node) => &node.condition,
        AstNodes::DoStatement(node) => &node.condition,
        AstNodes::SwitchStatement(node) => &node.selector,
        AstNodes::SwitchExpression(node) => &node.selector,
        AstNodes::SynchronizedStatement(node) => &node.lock,
        AstNodes::EnhancedForStatement(node) => &node.iterable,
        _ => return None,
    };
    Some(condition.span())
}

/// Whether the expression at `span` starts its line wherever it breaks: as a
/// statement, a lambda's or switch rule's body, an argument, an array
/// initializer's element, or the first operand of one. A body that takes
/// the layouts after its `->` starts its line only where they break before
/// it, which they tell the method chain that starts it.
pub fn starts_line(parent: &AstNodes<'_, '_>, span: Span) -> bool {
    let (parent, span) = past_first_operands(parent, span);
    match parent {
        AstNodes::ExpressionStatement(_)
        | AstNodes::LambdaExpression(_)
        | AstNodes::SwitchRule(_)
        | AstNodes::MethodCall(_)
        | AstNodes::ClassInstanceCreation(_)
        | AstNodes::EnumConstant(_)
        | AstNodes::ArrayInitializer(_) => true,
        AstNodes::QualifiedClassInstanceCreation(creation) => creation.qualifier.span() != span,
        AstNodes::ConstructorInvocation(invocation) => {
            invocation.qualifier.as_ref().is_none_or(|qualifier| qualifier.span() != span)
        }
        _ => false,
    }
}

/// Whether the expression at `span`, or code it is the first operand of, takes
/// the layouts after an operator: as an assigned value, a lambda's or switch
/// rule's body, or an enhanced `for`'s iterable.
pub fn starts_code_after_operator(parent: &AstNodes<'_, '_>, span: Span) -> bool {
    let (parent, span) = past_first_operands(parent, span);
    match parent {
        AstNodes::VariableDeclarator(_)
        | AstNodes::ElementValuePair(_)
        | AstNodes::LambdaExpression(_)
        | AstNodes::SwitchRule(_) => true,
        AstNodes::AssignmentExpression(assignment) => assignment.value.span() == span,
        AstNodes::EnhancedForStatement(statement) => statement.iterable.span() == span,
        _ => false,
    }
}

/// The parent and the span of the outermost expression that the one at `span`
/// is the first operand of, or its own.
fn past_first_operands<'n, 'a>(
    mut parent: &'n AstNodes<'n, 'a>,
    mut span: Span,
) -> (&'n AstNodes<'n, 'a>, Span) {
    loop {
        let first = match parent {
            AstNodes::BinaryExpression(binary) => binary.lhs.span(),
            AstNodes::InstanceofExpression(instanceof) => instanceof.operand.span(),
            AstNodes::ConditionalExpression(conditional) => conditional.condition.span(),
            _ => return (parent, span),
        };
        if first != span {
            return (parent, span);
        }
        span = parent.span();
        parent = parent.parent();
    }
}
