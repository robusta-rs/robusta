// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_diagnostics/src/service.rs

use std::{path::Path, sync::Arc};

use crate::{
    Error, FileReport, NamedSource, RobustaDiagnostic, Severity,
    reporter::{DiagnosticReporter, DiagnosticResult},
};

/// Receives each file's diagnostics, counts them, and renders them through a
/// [`DiagnosticReporter`].
///
/// The caller hands over one [`FileReport`] at a time, in the order its output
/// is written, and writes what [`report`](Self::report) and
/// [`finish`](Self::finish) return: a file the tool could not process reports
/// on standard error, and the rest of the run on the report's own stream.
pub struct DiagnosticService {
    reporter: Box<dyn DiagnosticReporter>,

    /// Whether to suppress warnings and report only errors.
    quiet: bool,

    /// Whether to suppress all diagnostics.
    silent: bool,

    /// Warning threshold used to determine the exit status.
    max_warnings: Option<usize>,

    warnings_count: usize,

    errors_count: usize,
}

impl DiagnosticService {
    /// Create a new [`DiagnosticService`] that will render diagnostics using the
    /// provided [`DiagnosticReporter`].
    pub fn new(reporter: Box<dyn DiagnosticReporter>) -> Self {
        Self {
            reporter,
            quiet: false,
            silent: false,
            max_warnings: None,
            warnings_count: 0,
            errors_count: 0,
        }
    }

    /// Set to `true` to only report errors and ignore warnings.
    ///
    /// Use [`with_silent`](DiagnosticService::with_silent) to disable reporting entirely.
    ///
    /// Default: `false`
    #[must_use]
    pub fn with_quiet(mut self, yes: bool) -> Self {
        self.quiet = yes;
        self
    }

    /// Set to `true` to disable reporting entirely, the closing output included.
    ///
    /// Use [`with_quiet`](DiagnosticService::with_quiet) to only disable reporting on warnings.
    ///
    /// Default: `false`
    #[must_use]
    pub fn with_silent(mut self, yes: bool) -> Self {
        self.silent = yes;
        self
    }

    /// Specify a warning threshold, which can be used to force exit with an error status if there
    /// are too many warning-level diagnostics. Errors do not count towards the warning limit.
    ///
    /// Use [`DiagnosticResult`](DiagnosticResult::max_warnings_exceeded) to check if too
    /// many warnings have been received.
    ///
    /// Default: [`None`]
    #[must_use]
    pub fn with_max_warnings(mut self, max_warnings: Option<usize>) -> Self {
        self.max_warnings = max_warnings;
        self
    }

    /// Check if the max warning threshold, as set by
    /// [`with_max_warnings`](DiagnosticService::with_max_warnings), has been exceeded.
    fn max_warnings_exceeded(&self, warnings_count: usize) -> bool {
        self.max_warnings.is_some_and(|max_warnings| warnings_count > max_warnings)
    }

    /// Attach the source code and display path to diagnostics, converting them
    /// into [`Error`]s.
    pub fn wrap_diagnostics(
        path: &Path,
        source_text: &str,
        diagnostics: Vec<RobustaDiagnostic>,
    ) -> Vec<Error> {
        let source = Self::named_source(path, source_text);
        diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.with_source_code(Arc::clone(&source)))
            .collect()
    }

    /// The source code and display path [`wrap_diagnostics`](Self::wrap_diagnostics)
    /// attaches. The path is the one the run displays, already relative and
    /// normalized to forward slashes.
    pub fn named_source(path: &Path, source_text: &str) -> Arc<NamedSource<String>> {
        Arc::new(NamedSource::new(path.to_string_lossy().into_owned(), source_text.to_owned()))
    }

    /// Count one file's diagnostics, then render those `--quiet` and
    /// `--silent` leave. Advice joins neither count.
    pub fn report(&mut self, mut report: FileReport) -> Option<String> {
        for severity in report.counted() {
            match severity {
                Severity::Warning => self.warnings_count += 1,
                Severity::Error => self.errors_count += 1,
                Severity::Advice => {}
            }
        }
        if self.silent {
            return None;
        }
        // `--quiet` follows ESLint by suppressing warnings but not errors.
        if self.quiet {
            report
                .retain_diagnostics(|diagnostic| diagnostic.severity() != Some(Severity::Warning));
        }
        if !report.is_reportable() {
            return None;
        }
        self.reporter.render_errors(report)
    }

    /// The run's totals, and the reporter's closing output unless `--silent`.
    pub fn finish(&mut self) -> (DiagnosticResult, Option<String>) {
        let result = DiagnosticResult::new(
            self.warnings_count,
            self.errors_count,
            self.max_warnings_exceeded(self.warnings_count),
        );
        let output = if self.silent { None } else { self.reporter.finish(&result) };
        (result, output)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use robusta_span::Span;

    use crate::{
        FileReport, RobustaDiagnostic, Severity,
        reporter::{DiagnosticReporter, DiagnosticResult},
    };

    use super::DiagnosticService;

    /// Records the messages of each batch it renders.
    struct BatchReporter(Arc<Mutex<Vec<Vec<String>>>>);

    impl DiagnosticReporter for BatchReporter {
        fn finish(&mut self, result: &DiagnosticResult) -> Option<String> {
            Some(format!("{} {}", result.warnings_count(), result.errors_count()))
        }

        fn render_errors(&mut self, report: FileReport) -> Option<String> {
            let messages = report.diagnostics().iter().map(ToString::to_string);
            self.0.lock().expect("batch lock").push(messages.collect());
            None
        }
    }

    fn report(diagnostics: &[(Severity, &str)]) -> FileReport {
        let path = Path::new("A.java");
        let diagnostics = diagnostics
            .iter()
            .map(|&(severity, message)| {
                RobustaDiagnostic::error(message, Span::empty(0)).with_severity(severity)
            })
            .collect();
        FileReport::new(path, None, DiagnosticService::wrap_diagnostics(path, "", diagnostics))
    }

    fn service() -> (DiagnosticService, Arc<Mutex<Vec<Vec<String>>>>) {
        let batches = Arc::new(Mutex::new(Vec::new()));
        (DiagnosticService::new(Box::new(BatchReporter(Arc::clone(&batches)))), batches)
    }

    #[test]
    fn renders_a_filtered_batch() {
        let (service, batches) = service();
        let mut service = service.with_quiet(true);

        service.report(report(&[
            (Severity::Warning, "hidden warning"),
            (Severity::Error, "visible error"),
            (Severity::Advice, "visible advice"),
        ]));
        service.report(report(&[(Severity::Warning, "hidden warning")]));
        let (result, finished) = service.finish();

        assert_eq!(*batches.lock().expect("batch lock"), [["visible error", "visible advice"]]);
        assert_eq!(result, DiagnosticResult::new(2, 1, false));
        assert_eq!(finished.as_deref(), Some("2 1"));
    }

    #[test]
    fn silent_counts_but_renders_nothing() {
        let (service, batches) = service();
        let mut service = service.with_silent(true).with_max_warnings(Some(0));

        service.report(report(&[(Severity::Warning, "warning"), (Severity::Error, "error")]));
        let (result, finished) = service.finish();

        assert!(batches.lock().expect("batch lock").is_empty());
        assert_eq!(result, DiagnosticResult::new(1, 1, true));
        assert_eq!(finished, None);
    }

    /// A preview counts the original's diagnostics while it reports the
    /// findings its fixes leave.
    #[test]
    fn counts_what_a_preview_found() {
        let (mut service, batches) = service();

        service.report(
            report(&[(Severity::Warning, "left by the fixes")])
                .with_found(vec![Severity::Error, Severity::Error]),
        );
        service.report(report(&[]).with_found(vec![Severity::Warning]));
        let (result, _) = service.finish();

        assert_eq!(*batches.lock().expect("batch lock"), [["left by the fixes"]]);
        assert_eq!(result, DiagnosticResult::new(1, 2, false));
    }

    #[test]
    fn max_warnings_is_exceeded_only_above_the_threshold() {
        for (max_warnings, exceeded) in [(None, false), (Some(2), false), (Some(1), true)] {
            let (service, _) = service();
            let mut service = service.with_max_warnings(max_warnings);

            service.report(report(&[(Severity::Warning, "one"), (Severity::Warning, "two")]));

            assert_eq!(service.finish().0.max_warnings_exceeded(), exceeded);
        }
    }
}
