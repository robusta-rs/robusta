// Adapted from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/crates/oxc_semantic/src/diagnostics.rs

use robusta_diagnostics::{RobustaDiagnostic, labeled_span};
use robusta_span::Span;

#[cold]
pub fn redeclaration(name: &str, declared: Span, redeclared: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error(format!("Identifier `{name}` has already been declared"), declared)
        .with_labels([
            labeled_span(declared, format!("`{name}` has already been declared here")),
            labeled_span(redeclared, "It can not be redeclared here"),
        ])
}

#[cold]
pub fn invalid_label_jump_target(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("Jump target cannot cross a lambda body or switch expression", span)
}

#[cold]
pub fn invalid_label_target(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("Use of undefined label", span)
}

#[cold]
pub fn invalid_label_non_iteration(labeled: Span, label: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error(
        "A `continue` statement can only jump to a label of an enclosing `for`, `while` or `do` statement",
        labeled,
    )
    .with_labels([
        labeled_span(labeled, "This is a non-iteration statement"),
        labeled_span(label, "for this label"),
    ])
}

#[cold]
pub fn invalid_break(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("Illegal break statement", span).with_help(
        "A `break` statement can only be used within an enclosing iteration or switch statement.",
    )
}

#[cold]
pub fn invalid_continue(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("Illegal continue statement: no surrounding iteration statement", span)
        .with_help(
            "A `continue` statement can only be used within an enclosing `for`, `while` or `do` statement.",
        )
}

#[cold]
pub fn label_redeclaration(name: &str, declared: Span, redeclared: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error(format!("Label `{name}` has already been declared"), declared)
        .with_labels([
            labeled_span(declared, format!("`{name}` has already been declared here")),
            labeled_span(redeclared, "It can not be redeclared here"),
        ])
}
