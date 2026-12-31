use std::borrow::Cow;

use robusta_diagnostics::{RobustaDiagnostic, Severity};
use robusta_language_server::LineIndex;
use robusta_linter::{Fix, FixKind, LintDiagnostic};
use robusta_span::Span;
use tower_lsp_server::gen_lsp_types::{
    Code, CodeDescription, Diagnostic, DiagnosticRelatedInformation, DiagnosticSeverity, Location,
    Message as LspMessage, Range, Uri,
};

use crate::baseline;

/// The fixes of one finding, the one that silences it last.
pub struct LinterCodeAction {
    pub range: Range,
    pub fixed_content: Vec<FixedContent>,
}

pub struct FixedContent {
    pub message: String,
    pub code: Cow<'static, str>,
    pub range: Range,
    pub kind: FixKind,
}

fn severity_to_lsp_severity(value: Severity) -> DiagnosticSeverity {
    match value {
        Severity::Error => DiagnosticSeverity::Error,
        Severity::Warning => DiagnosticSeverity::Warning,
        Severity::Advice => DiagnosticSeverity::Hint,
    }
}

fn span_to_range(span: Span, line_index: &LineIndex) -> Range {
    Range::new(line_index.position(span.start), line_index.position(span.end))
}

pub fn message_to_lsp_diagnostic(
    message: &RobustaDiagnostic,
    uri: &Uri,
    line_index: &LineIndex,
) -> Diagnostic {
    let related_information = if message.labels.is_empty() {
        None
    } else {
        Some(
            message
                .labels
                .iter()
                .map(|label| DiagnosticRelatedInformation {
                    location: Location {
                        uri: uri.clone(),
                        range: span_to_range(label.span(), line_index),
                    },
                    message: label.label().map_or_else(String::new, ToString::to_string),
                })
                .collect(),
        )
    };

    Diagnostic {
        range: span_to_range(message.primary_span(), line_index),
        severity: Some(severity_to_lsp_severity(message.severity)),
        code: message.code.as_ref().map(|code| Code::String(code.to_string())),
        message: LspMessage::String(get_full_message(message)),
        source: Some("robusta".into()),
        code_description: message
            .url
            .as_deref()
            .map(|url| CodeDescription { href: Uri::from(url) }),
        related_information,
        tags: None,
        data: None,
    }
}

/// Shows a finding with `severity` in place of its own, if the options set one.
pub fn finding_to_lsp_diagnostic(
    finding: &LintDiagnostic,
    severity: Option<DiagnosticSeverity>,
    uri: &Uri,
    line_index: &LineIndex,
) -> Diagnostic {
    let diagnostic = message_to_lsp_diagnostic(finding.diagnostic(), uri, line_index);
    Diagnostic { severity: severity.or(diagnostic.severity), ..diagnostic }
}

/// Shows an error that the baseline hides from `robusta lint` as information.
pub fn hidden_message_to_lsp_diagnostic(
    message: &RobustaDiagnostic,
    uri: &Uri,
    line_index: &LineIndex,
) -> Diagnostic {
    let full_message = get_full_message(message);
    Diagnostic {
        severity: Some(DiagnosticSeverity::Information),
        message: LspMessage::String(format!(
            "{full_message}\nnote: {} allows this error",
            baseline::FILE_NAME
        )),
        ..message_to_lsp_diagnostic(message, uri, line_index)
    }
}

/// Returns the fixes of a finding that `fix_kind` permits, or `None` if it has none.
pub fn message_to_code_action(
    message: &LintDiagnostic,
    fix_kind: FixKind,
    line_index: &LineIndex,
) -> Option<LinterCodeAction> {
    let rule_name = message.diagnostic().code.as_deref().unwrap_or("this");
    let fix = message.fix().filter(|fix| fix_kind.can_apply(fix.kind));
    let fixed_content = [fix, message.ignore_fix()]
        .into_iter()
        .flatten()
        .map(|fix| fix_to_fixed_content(fix, rule_name, line_index))
        .collect::<Vec<_>>();
    (!fixed_content.is_empty()).then(|| LinterCodeAction {
        range: span_to_range(message.span(), line_index),
        fixed_content,
    })
}

fn fix_to_fixed_content(fix: &Fix, rule_name: &str, line_index: &LineIndex) -> FixedContent {
    let message = match fix.kind {
        FixKind::IGNORE_FIX => format!("Disable {rule_name} for this line"),
        FixKind::UNSAFE_FIX => format!("Fix {rule_name} problem (unsafe)"),
        _ => format!("Fix {rule_name} problem"),
    };
    FixedContent {
        message,
        code: fix.content.clone(),
        range: span_to_range(fix.span, line_index),
        kind: fix.kind,
    }
}

/// Returns a full diagnostic message string, including the main message, help text, and note if present.
fn get_full_message(diagnostic: &RobustaDiagnostic) -> String {
    let mut message = diagnostic.message.to_string();
    if let Some(help) = &diagnostic.help {
        message.push_str("\nhelp: ");
        message.push_str(help);
    }
    if let Some(note) = &diagnostic.note {
        message.push_str("\nnote: ");
        message.push_str(note);
    }
    message
}

/// Hints at the other places that `diagnostics` label, each pointing back to its diagnostic.
pub fn generate_inverted_diagnostics(diagnostics: &[Diagnostic], uri: &Uri) -> Vec<Diagnostic> {
    let mut inverted_diagnostics = vec![];
    for d in diagnostics {
        let Some(related_info) = &d.related_information else {
            continue;
        };
        let related_information = Some(vec![DiagnosticRelatedInformation {
            location: Location { uri: uri.clone(), range: d.range },
            message: "original diagnostic".to_string(),
        }]);
        for r in related_info {
            if r.location.range == d.range {
                continue;
            }
            // If there is no message content for this span, then don't produce an additional diagnostic
            // which also has no content. This prevents issues where editors expect diagnostics to have messages.
            if r.message.is_empty() {
                continue;
            }
            inverted_diagnostics.push(Diagnostic {
                range: r.location.range,
                severity: Some(DiagnosticSeverity::Hint),
                code: None,
                message: LspMessage::String(r.message.clone()),
                source: d.source.clone(),
                code_description: None,
                related_information: related_information.clone(),
                tags: None,
                data: None,
            });
        }
    }
    inverted_diagnostics
}
