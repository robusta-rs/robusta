// Adapted from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/crates/oxc_semantic/src/diagnostics.rs

use robusta_diagnostics::RobustaDiagnostic;
use robusta_span::Span;

#[cold]
pub fn redeclaration(name: &str, declared: Span, redeclared: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error(format!("Identifier `{name}` has already been declared")).with_labels(
        [
            declared.label(format!("`{name}` has already been declared here")),
            redeclared.label("It can not be redeclared here"),
        ],
    )
}

#[cold]
pub fn invalid_label_jump_target(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("Jump target cannot cross a lambda body or switch expression")
        .with_label(span)
}

#[cold]
pub fn invalid_label_target(suggestion: Option<&str>, span: Span) -> RobustaDiagnostic {
    let mut diagnostic = RobustaDiagnostic::error("Use of undefined label").with_label(span);
    if let Some(suggestion) = suggestion {
        diagnostic = diagnostic.with_help(format!("Did you mean '{suggestion}'?"));
    }
    diagnostic
}

#[cold]
pub fn invalid_label_non_iteration(labeled: Span, label: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error(
        "A `continue` statement can only jump to a label of an enclosing `for`, `while` or `do` statement",
    )
    .with_labels([
        labeled.label("This is a non-iteration statement"),
        label.label("for this label"),
    ])
}

#[cold]
pub fn invalid_break(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("Illegal break statement")
        .with_help(
            "A `break` statement can only be used within an enclosing iteration or switch statement.",
        )
        .with_label(span)
}

#[cold]
pub fn invalid_continue(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error("Illegal continue statement: no surrounding iteration statement")
        .with_help(
            "A `continue` statement can only be used within an enclosing `for`, `while` or `do` statement.",
        )
        .with_label(span)
}

#[cold]
pub fn label_redeclaration(name: &str, declared: Span, redeclared: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error(format!("Label `{name}` has already been declared")).with_labels([
        declared.label(format!("`{name}` has already been declared here")),
        redeclared.label("It can not be redeclared here"),
    ])
}
