use robusta_diagnostics::{RobustaDiagnostic, labeled_span};
use robusta_span::Span;

// Adapted from https://github.com/oxc-project/oxc/blob/ee7d14d6c40d03b0f287bc66834bdf4ec95167ca/crates/oxc_semantic/src/diagnostics.rs
#[cold]
pub fn redeclaration(name: &str, declared: Span, redeclared: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::error(format!("Identifier `{name}` has already been declared"), declared)
        .with_labels([
            labeled_span(declared, format!("`{name}` has already been declared here")),
            labeled_span(redeclared, "It can not be redeclared here"),
        ])
}
