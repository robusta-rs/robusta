// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_napi/src/error.rs

use napi_derive::napi;

use robusta_diagnostics::{LabeledSpan, NamedSource, RobustaDiagnostic, SourceCode};

#[napi(object, use_nullable = true)]
pub struct RobustaError {
    pub severity: Severity,
    pub message: String,
    pub labels: Vec<ErrorLabel>,
    pub help_message: Option<String>,
    pub codeframe: Option<String>,
    /// The name of the lint rule.
    pub code: Option<String>,
    /// The page of the lint rule.
    pub url: Option<String>,
}

impl RobustaError {
    pub fn from_diagnostics(
        filename: &str,
        source_text: &str,
        diagnostics: impl IntoIterator<Item = RobustaDiagnostic>,
    ) -> Vec<Self> {
        let source = NamedSource::new(filename, source_text);
        diagnostics.into_iter().map(|e| Self::from_diagnostic(&source, e)).collect()
    }

    pub fn from_diagnostic<S: SourceCode>(named_source: &S, diagnostic: RobustaDiagnostic) -> Self {
        let mut error = Self::from(&diagnostic);
        error.codeframe = Some(diagnostic.render_with_source_code(named_source));
        error
    }
}

impl From<&RobustaDiagnostic> for RobustaError {
    fn from(diagnostic: &RobustaDiagnostic) -> Self {
        Self {
            severity: Severity::from(diagnostic.severity),
            message: diagnostic.message.to_string(),
            labels: diagnostic.labels.iter().map(ErrorLabel::from).collect(),
            help_message: diagnostic.help.as_ref().map(ToString::to_string),
            codeframe: None,
            code: diagnostic.code.as_ref().map(ToString::to_string),
            url: diagnostic.url.as_ref().map(ToString::to_string),
        }
    }
}

/// A labeled span, in UTF-8 bytes.
#[napi(object, use_nullable = true)]
pub struct ErrorLabel {
    pub message: Option<String>,
    pub start: u32,
    pub end: u32,
}

impl From<&LabeledSpan> for ErrorLabel {
    fn from(label: &LabeledSpan) -> Self {
        let span = label.span();
        Self { message: label.label().map(ToString::to_string), start: span.start, end: span.end }
    }
}

#[napi(string_enum)]
pub enum Severity {
    Error,
    Warning,
    Advice,
}

impl From<robusta_diagnostics::Severity> for Severity {
    fn from(value: robusta_diagnostics::Severity) -> Self {
        match value {
            robusta_diagnostics::Severity::Error => Self::Error,
            robusta_diagnostics::Severity::Warning => Self::Warning,
            robusta_diagnostics::Severity::Advice => Self::Advice,
        }
    }
}
