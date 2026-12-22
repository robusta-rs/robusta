// Adapted from https://github.com/oxc-project/oxc/blob/777d2d1b5cb7845740dd734bf85f420bc5c3e3a5/crates/oxc_diagnostics/src/lib.rs

//! Diagnostics, source positions, and report output.
//!
//! [`RobustaDiagnostic`] supplies severity, messages, source labels, help,
//! notes, and a page link to the graphical renderer. [`DiagnosticService`]
//! counts a run's diagnostics and renders them through a
//! [`DiagnosticReporter`]. [`Output`] writes stdout and stderr. Concrete
//! report formats live in the CLI.

use std::borrow::Cow;
use std::fmt;

pub use robusta_span::LabeledSpan;
use robusta_span::Span;

mod handlers;
mod named_source;
mod output;
mod protocol;
mod reporter;
mod service;
mod source_impls;

pub use handlers::{GraphicalReportHandler, GraphicalTheme, JSONReportHandler};
pub use named_source::NamedSource;
pub use output::Output;
pub use protocol::{Diagnostic, Severity, SourceCode};
pub use reporter::{DiagnosticReporter, DiagnosticResult, FileReport, Info, InfoPosition};
pub use service::DiagnosticService;

/// A source-backed diagnostic, ready to render.
pub type Error = Box<dyn Diagnostic + Send + Sync>;

/// The owned labels attached to a diagnostic. The common one- and two-label
/// cases are stored inline.
pub type Labels = smallvec::SmallVec<[LabeledSpan; 2]>;

/// The result type used across robusta: a value, or a fatal diagnostic.
pub type Result<T> = std::result::Result<T, RobustaDiagnostic>;

fn render(diagnostic: &dyn Diagnostic) -> String {
    let mut output = String::new();
    let _ = GraphicalReportHandler::new_themed(GraphicalTheme::none())
        .with_width(80)
        .with_links(false)
        .render_report(&mut output, diagnostic);
    output
}

/// Describes one problem robusta found: what is wrong, how severe it is, and
/// where in the source it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RobustaDiagnostic {
    pub severity: Severity,
    pub message: String,
    pub labels: Labels,
    pub help: Option<String>,
    pub note: Option<String>,
    /// The name of the lint rule that raised the diagnostic.
    pub code: Option<Cow<'static, str>>,
    pub url: Option<String>,
}

impl RobustaDiagnostic {
    pub fn error(message: impl Into<String>, span: Span) -> Self {
        Self::new(Severity::Error, message, span)
    }

    pub fn warning(message: impl Into<String>, span: Span) -> Self {
        Self::new(Severity::Warning, message, span)
    }

    fn new(severity: Severity, message: impl Into<String>, span: Span) -> Self {
        Self {
            severity,
            message: message.into(),
            labels: std::iter::once(unlabeled_span(span)).collect(),
            help: None,
            note: None,
            code: None,
            url: None,
        }
    }

    #[must_use]
    pub fn with_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    #[must_use]
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Add the name of the lint rule that raised this diagnostic.
    #[must_use]
    pub fn with_error_code(mut self, code: impl Into<Cow<'static, str>>) -> Self {
        self.code = Some(code.into());
        self
    }

    /// Add a URL that provides more information about this diagnostic.
    #[must_use]
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    /// Replace the diagnostic's labels with one label.
    #[must_use]
    pub fn with_label(mut self, label: LabeledSpan) -> Self {
        self.labels = std::iter::once(label).collect();
        self
    }

    /// Replace the diagnostic's labels with `labels`.
    #[must_use]
    pub fn with_labels(mut self, labels: impl IntoIterator<Item = LabeledSpan>) -> Self {
        self.labels = labels.into_iter().collect();
        self
    }

    /// Append one label without replacing existing labels.
    #[must_use]
    pub fn and_label(mut self, label: LabeledSpan) -> Self {
        self.labels.push(label);
        self
    }

    /// Append labels without replacing existing labels.
    #[must_use]
    pub fn and_labels(mut self, labels: impl IntoIterator<Item = LabeledSpan>) -> Self {
        self.labels.extend(labels);
        self
    }

    /// The location used by fixes, suppressions, positions, and report formats
    /// that support only one source range.
    pub fn primary_span(&self) -> Span {
        primary_label(&self.labels).map_or_else(|| Span::empty(0), LabeledSpan::span)
    }

    /// Remap every label through a source-coordinate translation.
    pub fn map_spans(&mut self, mut map: impl FnMut(Span) -> Span) {
        for label in &mut self.labels {
            label.set_span(map(label.span()));
        }
    }

    /// Add source code to this diagnostic so a renderer can quote it. Use
    /// [`NamedSource`] when a presentation path is available.
    ///
    /// The box can't outlive `source_code`. If `source_code` is `'static`,
    /// the box is an [`Error`].
    pub fn with_source_code<'s, T: SourceCode + 's>(
        self,
        source_code: T,
    ) -> Box<dyn Diagnostic + Send + Sync + 's> {
        Box::new(DiagnosticWithSource { diagnostic: self, source_code })
    }

    /// Attach source code and render without color, wrapped at 80 columns.
    pub fn render_with_source_code<T: SourceCode>(self, source_code: T) -> String {
        render(&DiagnosticWithSource { diagnostic: self, source_code })
    }
}

impl fmt::Display for RobustaDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message.fmt(formatter)
    }
}

impl std::error::Error for RobustaDiagnostic {}

impl Diagnostic for RobustaDiagnostic {
    fn help(&self) -> Option<Cow<'_, str>> {
        self.help.as_deref().map(Cow::Borrowed)
    }

    fn note(&self) -> Option<Cow<'_, str>> {
        self.note.as_deref().map(Cow::Borrowed)
    }

    fn url(&self) -> Option<Cow<'_, str>> {
        self.url.as_deref().map(Cow::Borrowed)
    }

    fn code(&self) -> Option<Cow<'_, str>> {
        self.code.as_deref().map(Cow::Borrowed)
    }

    fn severity(&self) -> Option<Severity> {
        Some(self.severity)
    }

    fn labels(&self) -> &[LabeledSpan] {
        &self.labels
    }
}

/// A diagnostic paired with the source its labels point into.
pub(crate) struct DiagnosticWithSource<D, S> {
    pub(crate) diagnostic: D,
    pub(crate) source_code: S,
}

impl<D: fmt::Debug, S> fmt::Debug for DiagnosticWithSource<D, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.diagnostic, f)
    }
}

impl<D: fmt::Display, S> fmt::Display for DiagnosticWithSource<D, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.diagnostic, f)
    }
}

impl<D: fmt::Debug + fmt::Display, S> std::error::Error for DiagnosticWithSource<D, S> {}

impl<D: Diagnostic, S: SourceCode> Diagnostic for DiagnosticWithSource<D, S> {
    fn code(&self) -> Option<Cow<'_, str>> {
        self.diagnostic.code()
    }

    fn severity(&self) -> Option<Severity> {
        self.diagnostic.severity()
    }

    fn help(&self) -> Option<Cow<'_, str>> {
        self.diagnostic.help()
    }

    fn note(&self) -> Option<Cow<'_, str>> {
        self.diagnostic.note()
    }

    fn url(&self) -> Option<Cow<'_, str>> {
        self.diagnostic.url()
    }

    fn labels(&self) -> &[LabeledSpan] {
        self.diagnostic.labels()
    }

    fn source_code(&self) -> Option<&dyn SourceCode> {
        Some(&self.source_code)
    }
}

/// Create an unlabeled source span for a diagnostic.
pub fn unlabeled_span(span: Span) -> LabeledSpan {
    LabeledSpan::underline(span)
}

/// Create a labeled secondary source span for a diagnostic.
pub fn labeled_span(span: Span, message: impl Into<String>) -> LabeledSpan {
    LabeledSpan::at(span, message)
}

/// Create the primary labeled source span for a diagnostic.
pub fn primary_labeled_span(span: Span, message: impl Into<String>) -> LabeledSpan {
    LabeledSpan::new_primary_with_span(Some(message.into()), span)
}

/// The primary label, or else the first.
fn primary_label(labels: &[LabeledSpan]) -> Option<&LabeledSpan> {
    labels.iter().find(|label| label.primary()).or_else(|| labels.first())
}

#[cfg(test)]
mod tests {
    use super::{RobustaDiagnostic, labeled_span, primary_labeled_span, render};
    use robusta_span::Span;

    #[test]
    fn primary_span_prefers_the_primary_label_then_the_first_label() {
        let first = Span::new(2, 4);
        let primary = Span::new(8, 10);
        let diagnostic = RobustaDiagnostic::error("problem", first).with_labels([
            labeled_span(first, "related"),
            primary_labeled_span(primary, "problem here"),
        ]);

        assert_eq!(diagnostic.primary_span(), primary);
        assert_eq!(RobustaDiagnostic::error("problem", first).primary_span(), first);
    }

    #[test]
    fn mapping_spans_preserves_label_text_and_primary_state() {
        let mut diagnostic = RobustaDiagnostic::error("problem", Span::new(2, 4)).with_labels([
            labeled_span(Span::new(2, 4), "related"),
            primary_labeled_span(Span::new(8, 10), "problem here"),
        ]);

        diagnostic.map_spans(|span| Span::new(span.start + 100, span.end + 200));

        let labels = &diagnostic.labels;
        assert_eq!(labels[0].span(), Span::new(102, 204));
        assert_eq!(labels[0].label(), Some("related"));
        assert!(!labels[0].primary());
        assert_eq!(labels[1].span(), Span::new(108, 210));
        assert_eq!(labels[1].label(), Some("problem here"));
        assert!(labels[1].primary());
        assert_eq!(diagnostic.primary_span(), Span::new(108, 210));
    }

    #[test]
    fn render_with_source_code_quotes_the_labeled_source() {
        let source = "class A {\n    int b = ;\n}\n";
        let rendered = RobustaDiagnostic::error("expected an expression", Span::new(22, 23))
            .render_with_source_code(source);

        let expected = "
  x expected an expression
   ,-[2:13]
 1 | class A {
 2 |     int b = ;
   :             ^
 3 | }
   `----
";
        assert_eq!(rendered, expected);
    }

    #[test]
    fn render_writes_a_linked_code_as_text() {
        let diagnostic = RobustaDiagnostic::error("empty block", Span::new(0, 2))
            .with_error_code("no-empty")
            .with_url("https://robusta.rs/docs/rules/no-empty");

        assert_eq!(render(&diagnostic), "\n  x no-empty: empty block\n");
    }
}
