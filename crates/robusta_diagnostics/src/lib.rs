// Adapted from https://github.com/oxc-project/oxc/blob/777d2d1b5cb7845740dd734bf85f420bc5c3e3a5/crates/oxc_diagnostics/src/lib.rs

//! Error data types and utilities for handling/reporting them.
//!
//! The main type in this module is [`RobustaDiagnostic`], which is used by all other Robusta tools
//! to report problems. It implements this crate's [`Diagnostic`] trait and can be rendered by the
//! included graphical and JSON report handlers.
//!
//! ## Reporting
//! [`DiagnosticService`] counts a run's diagnostics and renders them through a
//! [`DiagnosticReporter`](reporter::DiagnosticReporter). The CLI has one per report format.

mod file_report;
mod handlers;
mod named_source;
mod protocol;
mod service;
mod source_impls;

use std::{
    borrow::Cow,
    fmt::{self, Display},
    ops::{Deref, DerefMut},
};

use robusta_span::Span;

pub mod reporter;

pub use crate::service::DiagnosticService;
pub use crate::{
    file_report::FileReport,
    handlers::{GraphicalReportHandler, GraphicalTheme, JSONReportHandler},
    named_source::NamedSource,
    protocol::{Diagnostic, Severity, SourceCode},
};
pub use robusta_span::LabeledSpan;

pub type Error = Box<dyn Diagnostic + Send + Sync>;

pub type Result<T> = std::result::Result<T, RobustaDiagnostic>;

fn render(diagnostic: &dyn Diagnostic) -> String {
    let mut output = String::new();
    let _ = GraphicalReportHandler::new_themed(GraphicalTheme::none())
        .with_width(80)
        .with_links(false)
        .render_report(&mut output, diagnostic);
    output
}

/// Owned labels attached to a [`RobustaDiagnostic`].
///
/// The common one- and two-label cases are stored inline.
pub type Labels = smallvec::SmallVec<[LabeledSpan; 2]>;

/// Describes an error or warning that occurred.
///
/// Used by all Robusta tools.
#[derive(Debug, Clone, Eq, PartialEq)]
#[must_use]
pub struct RobustaDiagnostic {
    inner: Box<RobustaDiagnosticInner>,
}

impl Deref for RobustaDiagnostic {
    type Target = RobustaDiagnosticInner;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl DerefMut for RobustaDiagnostic {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct RobustaDiagnosticInner {
    pub message: Cow<'static, str>,
    pub labels: Labels,
    pub help: Option<Cow<'static, str>>,
    pub note: Option<Cow<'static, str>>,
    pub severity: Severity,
    pub code: Option<Cow<'static, str>>,
    pub url: Option<Cow<'static, str>>,
}

impl Display for RobustaDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message.fmt(f)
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

    fn severity(&self) -> Option<Severity> {
        Some(self.severity)
    }

    fn labels(&self) -> &[LabeledSpan] {
        &self.labels
    }

    fn code(&self) -> Option<Cow<'_, str>> {
        self.code.as_deref().map(Cow::Borrowed)
    }

    fn url(&self) -> Option<Cow<'_, str>> {
        self.url.as_deref().map(Cow::Borrowed)
    }
}

impl RobustaDiagnostic {
    #[cold]
    #[inline(never)]
    pub fn error<T: Into<Cow<'static, str>>>(message: T) -> Self {
        Self::new(Severity::Error, message.into())
    }

    #[cold]
    #[inline(never)]
    pub fn warn<T: Into<Cow<'static, str>>>(message: T) -> Self {
        Self::new(Severity::Warning, message.into())
    }

    // Outlined so the `Box` allocation + field initialization exists once in the binary
    // instead of being inlined into every diagnostic construction site.
    #[cold]
    #[inline(never)]
    fn new(severity: Severity, message: Cow<'static, str>) -> Self {
        Self {
            inner: Box::new(RobustaDiagnosticInner {
                message,
                labels: Labels::new(),
                help: None,
                note: None,
                severity,
                code: None,
                url: None,
            }),
        }
    }

    /// Add an error code to this diagnostic.
    #[inline]
    pub fn with_error_code<T: Into<Cow<'static, str>>>(mut self, code: T) -> Self {
        self.inner.code = Some(code.into());
        self
    }

    pub fn with_severity(mut self, severity: Severity) -> Self {
        self.inner.severity = severity;
        self
    }

    #[cold]
    #[inline(never)]
    pub fn with_help<T: Into<Cow<'static, str>>>(mut self, help: T) -> Self {
        self.inner.help = Some(help.into());
        self
    }

    #[cold]
    #[inline(never)]
    pub fn with_note<T: Into<Cow<'static, str>>>(mut self, note: T) -> Self {
        self.inner.note = Some(note.into());
        self
    }

    /// Set the label covering a problematic portion of source code.
    ///
    /// Existing labels will be removed. Use [`RobustaDiagnostic::and_label`] to append a label
    /// instead.
    pub fn with_label<T: Into<LabeledSpan>>(mut self, label: T) -> Self {
        self.inner.labels = std::iter::once(label.into()).collect();
        self
    }

    /// Add multiple labels covering problematic portions of source code.
    ///
    /// Existing labels will be removed. Use [`RobustaDiagnostic::and_labels`] to append labels
    /// instead.
    pub fn with_labels<L: Into<LabeledSpan>, T: IntoIterator<Item = L>>(
        mut self,
        labels: T,
    ) -> Self {
        self.inner.labels = labels.into_iter().map(Into::into).collect();
        self
    }

    /// Add a label to this diagnostic without clobbering existing labels.
    pub fn and_label<T: Into<LabeledSpan>>(mut self, label: T) -> Self {
        self.inner.labels.push(label.into());
        self
    }

    /// Add multiple labels to this diagnostic without clobbering existing labels.
    pub fn and_labels<L: Into<LabeledSpan>, T: IntoIterator<Item = L>>(
        mut self,
        labels: T,
    ) -> Self {
        self.inner.labels.extend(labels.into_iter().map(Into::into));
        self
    }

    /// Add a URL that provides more information about this diagnostic.
    pub fn with_url<S: Into<Cow<'static, str>>>(mut self, url: S) -> Self {
        self.inner.url = Some(url.into());
        self
    }

    /// Add source code to this diagnostic and convert it into a boxed [`Diagnostic`].
    ///
    /// The box can't outlive `source_code`.
    /// If `source_code` is `'static`, the box is an [`Error`].
    ///
    /// You should use a [`NamedSource`] if you have a file name as well as the source code.
    pub fn with_source_code<'s, T: SourceCode + 's>(
        self,
        source_code: T,
    ) -> Box<dyn Diagnostic + Send + Sync + 's> {
        Box::new(DiagnosticWithSource { diagnostic: self, source_code })
    }

    /// Attach source code and render using Robusta's deterministic non-interactive style.
    pub fn render_with_source_code<T: SourceCode>(self, source_code: T) -> String {
        render(&DiagnosticWithSource { diagnostic: self, source_code })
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
}

struct DiagnosticWithSource<S> {
    diagnostic: RobustaDiagnostic,
    source_code: S,
}

impl<S> fmt::Debug for DiagnosticWithSource<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.diagnostic, f)
    }
}

impl<S> Display for DiagnosticWithSource<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.diagnostic, f)
    }
}

impl<S> std::error::Error for DiagnosticWithSource<S> {}

impl<S: SourceCode> Diagnostic for DiagnosticWithSource<S> {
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

/// The primary label, or else the first.
fn primary_label(labels: &[LabeledSpan]) -> Option<&LabeledSpan> {
    labels.iter().find(|label| label.primary()).or_else(|| labels.first())
}

#[cfg(test)]
mod tests {
    use super::{RobustaDiagnostic, render};
    use robusta_span::Span;

    #[test]
    fn primary_span_prefers_the_primary_label_then_the_first_label() {
        let first = Span::new(2, 4);
        let primary = Span::new(8, 10);
        let diagnostic = RobustaDiagnostic::error("problem")
            .with_labels([first.label("related"), primary.primary_label("problem here")]);

        assert_eq!(diagnostic.primary_span(), primary);
        assert_eq!(RobustaDiagnostic::error("problem").with_label(first).primary_span(), first);
    }

    #[test]
    fn mapping_spans_preserves_label_text_and_primary_state() {
        let mut diagnostic = RobustaDiagnostic::error("problem").with_labels([
            Span::new(2, 4).label("related"),
            Span::new(8, 10).primary_label("problem here"),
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
        let rendered = RobustaDiagnostic::error("expected an expression")
            .with_label(Span::new(22, 23))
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
        let diagnostic = RobustaDiagnostic::error("empty block")
            .with_label(Span::new(0, 2))
            .with_error_code("no-empty")
            .with_url("https://robusta.rs/docs/rules/no-empty");

        assert_eq!(render(&diagnostic), "\n  x no-empty: empty block\n");
    }
}
