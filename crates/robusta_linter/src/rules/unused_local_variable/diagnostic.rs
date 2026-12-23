use robusta_diagnostics::RobustaDiagnostic;
use robusta_span::Span;

pub(super) fn unused_local_variable_diagnostic(name: &str, span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::warning(format!("local variable `{name}` is never read"), span)
        .with_help("Remove the unused binding and its writes.")
}
