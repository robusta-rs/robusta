use robusta_allocator::GetAddress;
use robusta_ast::{AstKind, ComponentPattern, Expression, Pattern, Statement};
use robusta_span::{GetSpan, Span};
use robusta_syntax::operator::{BinaryOp, UnaryOp};

use crate::{
    AstNodes, NodeId, ScopeId,
    completion::{can_complete_normally, has_break, has_break_in_javac_17},
    constant_evaluation::Unresolved,
};

/// What introduces a pattern variable on the way out of its pattern (JLS 6.3.1–6.3.2).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Introduced {
    WhenTrue,
    WhenFalse,
    ByStatement,
}

impl Introduced {
    /// What `!a` introduces of what `a` introduces as `self` (JLS 6.3.1.3).
    const fn negated(self) -> Self {
        match self {
            Self::WhenTrue => Self::WhenFalse,
            _ => Self::WhenTrue,
        }
    }

    /// What `a && b` or `a || b` introduces of what its operands introduce
    /// (JLS 6.3.1.1–6.3.1.2).
    fn kept_by(op: BinaryOp) -> Option<Self> {
        match op {
            BinaryOp::And => Some(Self::WhenTrue),
            BinaryOp::Or => Some(Self::WhenFalse),
            _ => None,
        }
    }
}

/// Where a pattern variable is in scope (JLS 6.3).
pub struct PatternScope<'a> {
    /// The scope the variable binds in.
    pub scope_id: ScopeId,
    /// The parts of it where the variable is definitely matched, in source order.
    pub parts: Vec<Span>,
    /// The unmatched branch of an `if`, when the last part holds only if the
    /// branch cannot complete normally. That can depend on any declaration in
    /// the file, so it is decided later.
    pub unmatched: Option<&'a Statement<'a>>,
    /// Whether the last part may not hold because javac releases differ from
    /// the JLS there. It follows the body of a `do` statement that introduces
    /// the variable (JLS 6.3.2.4), a labeled `if` that a `break` exits (JLS
    /// 6.3.2.7), or a loop with a `break` that only javac 17 takes for one out
    /// of the loop (JLS 6.3.2.3–6.3.2.5).
    pub javac_differs: bool,
    /// The name of an earlier pattern variable that the variable may not share
    /// its name with, though neither is in scope at the other (JLS 6.3.1,
    /// 14.30.1).
    pub redeclares: Option<Span>,
}

/// Where the variable `name` of the pattern at `pattern_id` is in scope.
/// `scope_id` is the scope the pattern is in.
///
/// Every statement counts as reachable, as it is in code that compiles.
pub fn pattern_scope<'a>(
    nodes: &AstNodes<'a>,
    pattern_id: NodeId,
    name: &str,
    mut scope_id: ScopeId,
) -> PatternScope<'a> {
    let mut parts = Vec::new();
    // The part after the statement that introduces the variable.
    let mut rest: Option<Span> = None;
    let mut unmatched = None;
    // The body of the loop that introduces the variable.
    let mut loop_body = None;
    let mut javac_differs = false;
    let mut redeclares = None;
    let mut introduced = Introduced::WhenTrue;
    let mut child = nodes.kind(pattern_id);
    for (id, node) in nodes.ancestors_enumerated(pattern_id) {
        match node.kind() {
            AstKind::RecordPattern(record) => {
                redeclares = redeclares.or_else(|| {
                    record
                        .components
                        .iter()
                        .take_while(|component| component.address() != child.address())
                        .find_map(|component| component_declaration(component, name))
                });
            }
            AstKind::ParenthesizedExpression(_) => {}
            AstKind::InstanceofExpression(instanceof)
                if instanceof.operand.address() != child.address() => {}
            AstKind::UnaryExpression(unary) if unary.op == UnaryOp::Not => {
                introduced = introduced.negated();
            }
            AstKind::BinaryExpression(binary)
                if matches!(binary.op, BinaryOp::And | BinaryOp::Or) =>
            {
                if Introduced::kept_by(binary.op) != Some(introduced) {
                    // Both operands may not introduce the name alike (JLS 6.3.1.1–6.3.1.2).
                    if binary.rhs.address() == child.address() {
                        redeclares = redeclares
                            .or_else(|| introduced_declaration(&binary.lhs, introduced, name));
                    }
                    break;
                }
                if binary.lhs.address() == child.address() {
                    parts.push(binary.rhs.span());
                }
            }
            AstKind::ConditionalExpression(conditional)
                if conditional.condition.address() == child.address() =>
            {
                let branch = if introduced == Introduced::WhenTrue {
                    &conditional.when_true
                } else {
                    &conditional.when_false
                };
                parts.push(branch.span());
                break;
            }
            AstKind::ConditionalExpression(conditional) => {
                // An operand may not introduce a name an earlier one also
                // introduces (JLS 6.3.1.4).
                let earlier = if conditional.when_true.address() == child.address() {
                    introduced_declaration(&conditional.condition, Introduced::WhenFalse, name)
                } else {
                    introduced_declaration(&conditional.condition, Introduced::WhenTrue, name)
                        .or_else(|| {
                            introduced_declaration(&conditional.when_true, introduced, name)
                        })
                };
                redeclares = redeclares.or(earlier);
                break;
            }
            AstKind::CasePatternLabel(label) => {
                // The label's patterns, and its guard when true, reach the rest of
                // its rule or case.
                let is_guard =
                    label.guard.as_ref().is_some_and(|guard| guard.address() == child.address());
                if !is_guard || introduced == Introduced::WhenTrue {
                    parts.push(Span::new(child.span().end, nodes.parent_kind(id).span().end));
                }
                break;
            }
            AstKind::IfStatement(statement) if statement.condition.address() == child.address() => {
                let (matched, other) = match (&statement.else_branch, introduced) {
                    (None, Introduced::WhenTrue) => {
                        parts.push(statement.then_branch.span());
                        break;
                    }
                    (None, _) => (None, &statement.then_branch),
                    (Some(else_branch), Introduced::WhenTrue) => {
                        (Some(&statement.then_branch), else_branch)
                    }
                    (Some(else_branch), _) => (Some(else_branch), &statement.then_branch),
                };
                if let Some(matched) = matched {
                    parts.push(matched.span());
                    // Only a branch that can complete normally carries the variable
                    // past the `if` (JLS 6.3.2.2).
                    if can_complete_normally(matched, &Unresolved) == Some(false) {
                        break;
                    }
                }
                unmatched = Some(other);
                introduced = Introduced::ByStatement;
            }
            AstKind::WhileStatement(statement)
                if statement.condition.address() == child.address() =>
            {
                if introduced == Introduced::WhenTrue {
                    parts.push(statement.body.span());
                    break;
                }
                if has_break(&statement.body, None) {
                    break;
                }
                loop_body = Some(&statement.body);
                introduced = Introduced::ByStatement;
            }
            AstKind::DoStatement(statement) if statement.condition.address() == child.address() => {
                if introduced == Introduced::WhenTrue || has_break(&statement.body, None) {
                    break;
                }
                loop_body = Some(&statement.body);
                introduced = Introduced::ByStatement;
            }
            AstKind::ForStatement(statement)
                if statement
                    .condition
                    .as_ref()
                    .is_some_and(|condition| condition.address() == child.address()) =>
            {
                if introduced == Introduced::WhenTrue {
                    let start =
                        statement.update.as_ref().map_or(statement.body.span(), GetSpan::span);
                    parts.push(Span::new(start.start, statement.body.span().end));
                    break;
                }
                if has_break(&statement.body, None) {
                    break;
                }
                loop_body = Some(&statement.body);
                introduced = Introduced::ByStatement;
                // The statement's own scope ends with it.
                scope_id = node.scope_id();
            }
            AstKind::LabeledStatement(statement) if introduced == Introduced::ByStatement => {
                // javac ignores a `break` out of a `do` statement whose body
                // introduces the variable, and javac 17 also one out of an `if`.
                if !javac_differs && has_break(&statement.statement, Some(statement.label.name)) {
                    if unmatched.is_none() {
                        break;
                    }
                    javac_differs = true;
                }
            }
            kind @ (AstKind::DoStatement(_) | AstKind::Block(_) | AstKind::SwitchCase(_))
                if introduced == Introduced::ByStatement =>
            {
                let start = rest.map_or(child.span().end, |rest| rest.start);
                rest = Some(Span::new(start, kind.span().end));
                if !matches!(kind, AstKind::DoStatement(_)) {
                    break;
                }
                javac_differs = true;
            }
            _ => break,
        }
        child = node.kind();
    }
    // These say when the part after the statement holds, so none applies without one.
    let unmatched = unmatched.filter(|_| rest.is_some());
    let javac_differs =
        rest.is_some() && (javac_differs || loop_body.is_some_and(has_break_in_javac_17));
    parts.extend(rest);
    PatternScope { scope_id, parts, unmatched, javac_differs, redeclares }
}

/// The name of the variable `name` that `expression` introduces when true or
/// when false, as `introduced` says (JLS 6.3.1).
fn introduced_declaration(
    expression: &Expression<'_>,
    introduced: Introduced,
    name: &str,
) -> Option<Span> {
    match expression {
        Expression::Parenthesized(parenthesized) => {
            introduced_declaration(&parenthesized.expression, introduced, name)
        }
        Expression::Unary(unary) if unary.op == UnaryOp::Not => {
            introduced_declaration(&unary.operand, introduced.negated(), name)
        }
        Expression::Binary(binary) if Introduced::kept_by(binary.op) == Some(introduced) => {
            introduced_declaration(&binary.lhs, introduced, name)
                .or_else(|| introduced_declaration(&binary.rhs, introduced, name))
        }
        Expression::Instanceof(instanceof) if introduced == Introduced::WhenTrue => {
            instanceof.rhs.as_pattern().and_then(|pattern| pattern_declaration(pattern, name))
        }
        _ => None,
    }
}

/// The name of the variable `name` that `pattern` declares (JLS 14.30.1).
fn pattern_declaration(pattern: &Pattern<'_>, name: &str) -> Option<Span> {
    match pattern {
        Pattern::TypePattern(pattern) => pattern
            .declaration
            .declarators
            .iter()
            .find(|declarator| declarator.name.name == name)
            .map(|declarator| declarator.name.span),
        Pattern::RecordPattern(pattern) => {
            pattern.components.iter().find_map(|component| component_declaration(component, name))
        }
    }
}

fn component_declaration(component: &ComponentPattern<'_>, name: &str) -> Option<Span> {
    component.as_pattern().and_then(|pattern| pattern_declaration(pattern, name))
}
