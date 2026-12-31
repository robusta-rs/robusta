use robusta_ast::{AstKind, BreakStatement, ContinueStatement, LabelIdentifier, LabeledStatement};
use robusta_diagnostics::RobustaDiagnostic;
use robusta_span::{GetSpan, Span, best_match};

use crate::{SemanticBuilder, builder::is_type_scope, diagnostics};

/// Threshold for edit distance when suggesting similar names
const SUGGESTION_THRESHOLD: usize = 2;

pub fn check_break_statement(stmt: &BreakStatement, ctx: &SemanticBuilder<'_>) {
    // It is a compile-time error if a break statement has no break target in
    // its method, constructor, initializer, lambda body, or switch expression
    // (JLS 14.15). javac lets one without a label leave a switch expression
    // when its target is then a `switch` statement.
    let mut left_switch_expression = false;
    for kind in ctx.nodes.ancestor_kinds(ctx.current_node_id) {
        match kind {
            AstKind::SwitchExpression(_) if stmt.label.is_none() => left_switch_expression = true,
            kind if is_jump_boundary(kind) => {
                return ctx.error(stmt.label.as_ref().map_or_else(
                    || diagnostics::invalid_break(stmt.span),
                    |label| missing_label_target(kind, label, ctx),
                ));
            }
            AstKind::LabeledStatement(labeled_statement)
                if stmt
                    .label
                    .as_ref()
                    .is_some_and(|label| label.name == labeled_statement.label.name) =>
            {
                break;
            }
            kind if stmt.label.is_none() && is_break_target(kind, stmt.span) => {
                if left_switch_expression && kind.is_iteration_statement() {
                    return ctx.error(diagnostics::invalid_break(stmt.span));
                }
                break;
            }
            _ => {}
        }
    }
}

/// Whether `kind` is the target of a `break` without a label at `span` inside
/// it. One that a switch expression holds in a selector or a loop's header has
/// its target further out, except that javac counts a `for` update as part of
/// the loop.
fn is_break_target(kind: AstKind<'_>, span: Span) -> bool {
    match kind {
        AstKind::SwitchStatement(stmt) => !stmt.selector.span().contains_inclusive(span),
        AstKind::WhileStatement(stmt) => stmt.body.span().contains_inclusive(span),
        AstKind::DoStatement(stmt) => stmt.body.span().contains_inclusive(span),
        AstKind::ForStatement(stmt) => {
            stmt.body.span().contains_inclusive(span)
                || stmt.update.as_ref().is_some_and(|it| it.span.contains_inclusive(span))
        }
        AstKind::EnhancedForStatement(stmt) => stmt.body.span().contains_inclusive(span),
        _ => false,
    }
}

pub fn check_continue_statement(stmt: &ContinueStatement, ctx: &SemanticBuilder<'_>) {
    // It is a compile-time error if a continue statement has no continue
    // target in its method, constructor, initializer, lambda body, or switch
    // expression, or if its target is not a `while`, `do`, or `for` statement
    // (JLS 14.16).
    for kind in ctx.nodes.ancestor_kinds(ctx.current_node_id) {
        match kind {
            kind if is_jump_boundary(kind) => {
                return ctx.error(stmt.label.as_ref().map_or_else(
                    || diagnostics::invalid_continue(stmt.span),
                    |label| missing_label_target(kind, label, ctx),
                ));
            }
            AstKind::LabeledStatement(labeled_statement) => match &stmt.label {
                // The labeled statement itself is the target, so in
                // `a: b: while (…)` the label `a` is not a loop's.
                Some(label) if label.name == labeled_statement.label.name => {
                    if labeled_statement.statement.is_iteration_statement() {
                        break;
                    }
                    return ctx.error(diagnostics::invalid_label_non_iteration(
                        labeled_statement.label.span,
                        label.span,
                    ));
                }
                _ => {}
            },
            kind if kind.is_iteration_statement() && stmt.label.is_none() => break,
            _ => {}
        }
    }
}

/// Whether a jump's target search stops at `kind`: a jump never leaves its
/// method, constructor, initializer, lambda body, or switch expression (JLS
/// 14.15, 14.16). Around a switch expression outside all of these, as in a
/// field's initializer or an annotation, it stops at the type's body or the
/// compilation unit.
const fn is_jump_boundary(kind: AstKind<'_>) -> bool {
    is_type_scope(kind)
        || matches!(
            kind,
            AstKind::MethodDeclaration(_)
                | AstKind::ConstructorDeclaration(_)
                | AstKind::CompactConstructorDeclaration(_)
                | AstKind::InitializerBlock(_)
                | AstKind::LambdaExpression(_)
                | AstKind::SwitchExpression(_)
                | AstKind::CompilationUnit(_)
        )
}

/// The error for a jump to `label` whose target search stopped at `boundary`.
/// A lambda body or switch expression may sit inside a statement with that
/// label; a method, constructor, or initializer holds every statement.
fn missing_label_target(
    boundary: AstKind<'_>,
    label: &LabelIdentifier<'_>,
    ctx: &SemanticBuilder<'_>,
) -> RobustaDiagnostic {
    if matches!(boundary, AstKind::LambdaExpression(_) | AstKind::SwitchExpression(_)) {
        diagnostics::invalid_label_jump_target(label.span)
    } else {
        let suggestion = best_match(label.name, collect_label_names(ctx), SUGGESTION_THRESHOLD);
        diagnostics::invalid_label_target(suggestion, label.span)
    }
}

fn collect_label_names<'a>(ctx: &SemanticBuilder<'a>) -> Vec<&'a str> {
    let mut labels = Vec::new();
    for kind in ctx.nodes.ancestor_kinds(ctx.current_node_id) {
        if let AstKind::LabeledStatement(labeled_statement) = kind {
            labels.push(labeled_statement.label.name);
        } else if is_jump_boundary(kind) {
            break;
        }
    }
    labels
}

pub fn check_labeled_statement(stmt: &LabeledStatement, ctx: &SemanticBuilder<'_>) {
    // It is a compile-time error if a label is used again within the
    // statement it labels (JLS 14.7).
    for kind in ctx.nodes.ancestor_kinds(ctx.current_node_id) {
        match kind {
            // A class declared within the statement starts a fresh set of
            // labels, as javac has it; a lambda body does not.
            kind if is_type_scope(kind) => break,
            AstKind::LabeledStatement(label_stmt) if stmt.label.name == label_stmt.label.name => {
                return ctx.error(diagnostics::label_redeclaration(
                    stmt.label.name,
                    label_stmt.label.span,
                    stmt.label.span,
                ));
            }
            _ => {}
        }
    }
}
