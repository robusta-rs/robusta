use robusta_diagnostics::RobustaDiagnostic;
use robusta_span::Span;

pub(super) fn unused_local_variable_diagnostic(name: &str, span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::warn(format!("local variable `{name}` is never read"))
        .with_help("Remove the unused binding and its writes.")
        .with_label(span)
}
