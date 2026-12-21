// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_diagnostics/src/reporter.rs

//! [Reporters](DiagnosticReporter) for rendering diagnostics, and the
//! per-file [`FileReport`] they render.

use std::borrow::Cow;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use robusta_span::{LabeledSpan, Span};

use crate::{
    Diagnostic, Labels, NamedSource, RobustaDiagnostic, Severity, SourceCode, SourcePosition,
    SourceRange,
};

/// Reporters render diagnostics to some format.
///
/// Reporters get used by [`DiagnosticService`](crate::DiagnosticService) when
/// it receives a file's diagnostics.
pub trait DiagnosticReporter {
    /// Lifecycle hook that gets called when no more diagnostics will be reported.
    ///
    /// Some reporters store all diagnostics in memory, then render them all at once.
    fn finish(&mut self, result: &DiagnosticResult) -> Option<String>;

    /// Render one file's diagnostics. Returns [`None`] when there is nothing to
    /// write now, such as when the reporter stores them for [`finish`](Self::finish).
    fn render_errors(&mut self, report: FileReport) -> Option<String>;
}

/// [`DiagnosticResult`] will be submitted to the reporter when the
/// [`DiagnosticService`](crate::DiagnosticService) is finished receiving all files.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagnosticResult {
    /// Total number of warnings received
    warnings_count: usize,

    /// Total number of errors received
    errors_count: usize,

    /// Whether the warnings exceeded `--max-warnings`
    max_warnings_exceeded: bool,
}

impl DiagnosticResult {
    pub fn new(warnings_count: usize, errors_count: usize, max_warnings_exceeded: bool) -> Self {
        Self { warnings_count, errors_count, max_warnings_exceeded }
    }

    /// Get the number of warning-level diagnostics received.
    pub fn warnings_count(&self) -> usize {
        self.warnings_count
    }

    /// Get the number of error-level diagnostics received.
    pub fn errors_count(&self) -> usize {
        self.errors_count
    }

    /// Whether the warnings exceeded `--max-warnings`.
    pub fn max_warnings_exceeded(&self) -> bool {
        self.max_warnings_exceeded
    }
}

/// Rule ID and optional one-sentence description.
#[derive(Debug, Clone, Copy)]
pub struct RuleInfo {
    pub id: &'static str,
    pub summary: Option<&'static str>,
}

/// A finding with a byte span and one-based source range.
#[derive(Debug)]
pub struct Finding {
    rule: RuleInfo,
    diagnostic: RobustaDiagnostic,
    range: SourceRange,
    /// The source of the [`FileReport`] that holds this finding.
    source: Option<Arc<NamedSource<String>>>,
}

impl Finding {
    pub fn new(
        rule: RuleInfo,
        severity: Severity,
        message: impl Into<String>,
        span: Span,
        range: SourceRange,
    ) -> Self {
        Self {
            rule,
            diagnostic: RobustaDiagnostic::warning(message, span).with_severity(severity),
            range,
            source: None,
        }
    }

    /// Construct a finding without projecting away labels, help, or notes.
    pub fn from_diagnostic(
        rule: RuleInfo,
        diagnostic: RobustaDiagnostic,
        range: SourceRange,
    ) -> Self {
        Self { rule, diagnostic, range, source: None }
    }

    /// Construct a finding without a source position or label.
    /// Graphical reports show the message alone.
    pub fn without_position(
        rule: RuleInfo,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        Self {
            rule,
            diagnostic: RobustaDiagnostic {
                severity,
                message: message.into(),
                labels: Labels::new(),
                help: None,
                note: None,
                url: None,
            },
            range: SourceRange::point(SourcePosition { line: 0, column: 0 }),
            source: None,
        }
    }

    /// The rule that raised this finding.
    pub fn rule(&self) -> RuleInfo {
        self.rule
    }

    /// The identifier of the rule that raised this finding.
    pub fn rule_id(&self) -> &'static str {
        self.rule.id
    }

    pub fn severity(&self) -> Severity {
        self.diagnostic.severity
    }

    pub fn message(&self) -> &str {
        &self.diagnostic.message
    }

    pub fn help(&self) -> Option<&str> {
        self.diagnostic.help.as_deref()
    }

    /// The finding's one-based start and exclusive end positions.
    pub fn range(&self) -> SourceRange {
        self.range
    }

    /// Whether this finding has a resolved one-based source position.
    pub fn has_position(&self) -> bool {
        self.range.start.line != 0 && self.range.start.column != 0
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.diagnostic.fmt(formatter)
    }
}

impl std::error::Error for Finding {}

impl Diagnostic for Finding {
    fn help(&self) -> Option<Cow<'_, str>> {
        self.diagnostic.help.as_deref().map(Cow::Borrowed)
    }

    fn note(&self) -> Option<Cow<'_, str>> {
        self.diagnostic.note.as_deref().map(Cow::Borrowed)
    }

    fn url(&self) -> Option<Cow<'_, str>> {
        self.diagnostic.url.as_deref().map(Cow::Borrowed)
    }

    fn severity(&self) -> Option<Severity> {
        Some(self.diagnostic.severity)
    }

    fn labels(&self) -> &[LabeledSpan] {
        &self.diagnostic.labels
    }

    fn code(&self) -> Option<Cow<'_, str>> {
        (!self.rule.id.is_empty()).then_some(Cow::Borrowed(self.rule.id))
    }

    fn source_code(&self) -> Option<&dyn SourceCode> {
        self.source.as_deref().map(|source| source as &dyn SourceCode)
    }
}

/// Everything a reporter needs to know about one processed file.
#[derive(Debug)]
pub struct FileReport {
    /// The display path, already normalized to forward slashes.
    path: String,
    /// `Some(false)` means would reformat. `None` means unchecked.
    formatted: Option<bool>,
    findings: Vec<Finding>,
    /// In a preview whose fixes change the file, the severities of the
    /// original's diagnostics, which the run counts in place of the findings
    /// the fixes leave.
    found: Option<Vec<Severity>>,
    /// Whether the tool could not process the file, which reports on standard
    /// error rather than in the run's report.
    failure: bool,
}

impl FileReport {
    /// Attach the source and display path to each of the file's findings.
    pub fn new(
        display_path: &Path,
        source: impl Into<String>,
        formatted: Option<bool>,
        mut findings: Vec<Finding>,
    ) -> Self {
        let path = display_path.to_string_lossy().into_owned();
        if !findings.is_empty() {
            let source = Arc::new(NamedSource::new(path.clone(), source.into()));
            for finding in &mut findings {
                finding.source = Some(Arc::clone(&source));
            }
        }
        FileReport { path, formatted, findings, found: None, failure: false }
    }

    /// Count `found`, the severities of the original's diagnostics, in place
    /// of the findings a preview's fixes leave.
    #[must_use]
    pub fn with_found(mut self, found: Vec<Severity>) -> Self {
        self.found = Some(found);
        self
    }

    /// Mark the report as a failure to read, write, or transform the file.
    #[must_use]
    pub fn with_failure(mut self) -> Self {
        self.failure = true;
        self
    }

    /// The file's verbatim display path.
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// The severities the run counts for this file.
    pub fn counted(&self) -> impl Iterator<Item = Severity> + '_ {
        let findings = self.found.is_none().then(|| self.findings.iter().map(Finding::severity));
        self.found.iter().flatten().copied().chain(findings.into_iter().flatten())
    }

    /// Keep only the findings `keep` accepts.
    pub fn retain_findings(&mut self, keep: impl FnMut(&Finding) -> bool) {
        self.findings.retain(keep);
    }

    /// Whether the file is formatted, or `None` when unchecked.
    pub fn formatted(&self) -> Option<bool> {
        self.formatted
    }

    /// Whether the file would be reformatted by the checked-in policy.
    pub fn would_reformat(&self) -> bool {
        self.formatted == Some(false)
    }

    /// Whether the tool could not process the file.
    pub fn is_failure(&self) -> bool {
        self.failure
    }

    /// Whether the file has a finding or would be reformatted.
    pub fn is_reportable(&self) -> bool {
        !self.findings.is_empty() || self.would_reformat()
    }
}
