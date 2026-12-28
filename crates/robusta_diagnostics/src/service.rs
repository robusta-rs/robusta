// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_diagnostics/src/service.rs

use std::{
    path::{Path, PathBuf, absolute},
    sync::Arc,
};

use cow_utils::CowUtils;
use percent_encoding::AsciiSet;

use crate::{
    Error, FileReport, NamedSource, RobustaDiagnostic, Severity,
    reporter::{DiagnosticReporter, DiagnosticResult},
};

/// Receives each file's diagnostics, counts them, and renders them through a
/// [`DiagnosticReporter`].
///
/// The caller hands over one [`FileReport`] at a time, in the order its output
/// is written, and writes what [`report`](Self::report) and
/// [`finish`](Self::finish) return.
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

    /// Set to `true` to disable reporting entirely.
    ///
    /// Use [`with_quiet`](DiagnosticService::with_quiet) to only disable reporting on warnings.
    ///
    /// Default is `false`.
    #[must_use]
    pub fn with_silent(mut self, yes: bool) -> Self {
        self.silent = yes;
        self
    }

    /// Specify a warning threshold, which can be used to force exit with an error status if there
    /// are too many warning-level rule violations in your project. Errors do not count towards the
    /// warning limit.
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
    /// into [`Error`]s. See [`named_source`](Self::named_source) for `takes_url`.
    pub fn wrap_diagnostics(
        path: &Path,
        source_text: &str,
        diagnostics: Vec<RobustaDiagnostic>,
        takes_url: bool,
    ) -> Vec<Error> {
        let source = Self::named_source(path, source_text, takes_url);
        diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.with_source_code(Arc::clone(&source)))
            .collect()
    }

    /// The source code and display path [`wrap_diagnostics`](Self::wrap_diagnostics)
    /// attaches. The path is the one the run displays, already relative and
    /// normalized to forward slashes.
    ///
    /// JetBrains terminals do not reliably link a relative path, so a report
    /// that `takes_url` names the file by its URL there.
    pub fn named_source(
        path: &Path,
        source_text: &str,
        takes_url: bool,
    ) -> Arc<NamedSource<String>> {
        let is_jetbrains =
            std::env::var("TERMINAL_EMULATOR").is_ok_and(|x| x.eq("JetBrains-JediTerm"));

        let path_display = if takes_url && is_jetbrains { from_file_path(path) } else { None }
            .unwrap_or_else(|| path.to_string_lossy().into_owned());

        Arc::new(NamedSource::new(path_display, source_text.to_owned()))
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
        if report.diagnostics().is_empty() {
            return None;
        }
        self.reporter.render_errors(report)
    }

    /// The run's totals, and the reporter's closing output.
    pub fn finish(&mut self) -> (DiagnosticResult, Option<String>) {
        let result = DiagnosticResult::new(
            self.warnings_count,
            self.errors_count,
            self.max_warnings_exceeded(self.warnings_count),
        );
        let output = self.reporter.finish(&result);
        (result, output)
    }
}

// The following from_file_path implementation is from tower-lsp-community/tower-lsp-server
// available under the MIT License or Apache 2.0 License.
//
// Copyright (c) 2023 Eyal Kalderon
// https://github.com/tower-lsp-community/tower-lsp-server/blob/85506ddcbd108c514438e0b62e0eb858c812adcf/src/uri_ext.rs

const ASCII_SET: AsciiSet =
    // RFC3986 allows only alphanumeric characters, `-`, `.`, `_`, and `~` in the path.
    percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~')
        // we do not want path separators to be percent-encoded
        .remove(b'/');

fn from_file_path(path: &Path) -> Option<String> {
    // Unlike `canonicalize`, this names a symlink rather than its target.
    let path = absolute(path).ok()?;

    if cfg!(windows) {
        // we want to write a triple-slash path for Windows paths
        // it's a shorthand for `file://localhost/C:/Windows` with the `localhost` omitted.
        let mut components = path.components();
        let drive = components.next()?;

        Some(format!(
            "file:///{}{}",
            drive.as_os_str().to_string_lossy().cow_replace('\\', "/"),
            // Skip encoding ":" in the drive "C:/".
            percent_encoding::utf8_percent_encode(
                &components.collect::<PathBuf>().to_string_lossy().cow_replace('\\', "/"),
                &ASCII_SET
            )
        ))
    } else {
        Some(format!(
            "file://{}",
            percent_encoding::utf8_percent_encode(&path.to_string_lossy(), &ASCII_SET)
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use robusta_span::Span;

    use crate::{
        FileReport, RobustaDiagnostic, Severity,
        reporter::{DiagnosticReporter, DiagnosticResult},
        service::from_file_path,
    };

    use super::DiagnosticService;

    fn with_schema(path: &str) -> String {
        const EXPECTED_SCHEMA: &str = if cfg!(windows) { "file:///" } else { "file://" };
        format!("{EXPECTED_SCHEMA}{path}")
    }

    #[test]
    #[cfg(unix)]
    fn test_path_to_uri() {
        let paths = [
            PathBuf::from("/some/path/to/file.txt"),
            PathBuf::from("/some/path/to/file with spaces.txt"),
            PathBuf::from("/some/path/[[...rest]]/file.txt"),
            PathBuf::from("/some/path/to/файл.txt"),
            PathBuf::from("/some/path/to/文件.txt"),
        ];

        let expected = [
            with_schema("/some/path/to/file.txt"),
            with_schema("/some/path/to/file%20with%20spaces.txt"),
            with_schema("/some/path/%5B%5B...rest%5D%5D/file.txt"),
            with_schema("/some/path/to/%D1%84%D0%B0%D0%B9%D0%BB.txt"),
            with_schema("/some/path/to/%E6%96%87%E4%BB%B6.txt"),
        ];

        for (path, expected) in paths.iter().zip(expected) {
            let uri = from_file_path(path).unwrap();
            assert_eq!(uri, expected);
        }
    }

    #[test]
    #[cfg(windows)]
    fn test_path_to_uri_windows() {
        // The CLI hands over display paths, which use forward slashes.
        let paths = [
            PathBuf::from("C:\\some\\path\\to\\file.txt"),
            PathBuf::from("C:/some/path/to/file.txt"),
            PathBuf::from("C:\\some\\path\\to\\file with spaces.txt"),
            PathBuf::from("C:\\some\\path\\[[...rest]]\\file.txt"),
            PathBuf::from("C:\\some\\path\\to\\файл.txt"),
            PathBuf::from("C:\\some\\path\\to\\文件.txt"),
        ];

        let expected = [
            with_schema("C:/some/path/to/file.txt"),
            with_schema("C:/some/path/to/file.txt"),
            with_schema("C:/some/path/to/file%20with%20spaces.txt"),
            with_schema("C:/some/path/%5B%5B...rest%5D%5D/file.txt"),
            with_schema("C:/some/path/to/%D1%84%D0%B0%D0%B9%D0%BB.txt"),
            with_schema("C:/some/path/to/%E6%96%87%E4%BB%B6.txt"),
        ];

        for (path, expected) in paths.iter().zip(expected) {
            let uri = from_file_path(path).unwrap();
            assert_eq!(uri, expected);
        }
    }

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

    fn report(diagnostics: &[(Severity, &'static str)]) -> FileReport {
        let path = Path::new("A.java");
        let diagnostics = diagnostics
            .iter()
            .map(|&(severity, message)| {
                RobustaDiagnostic::error(message).with_label(Span::empty(0)).with_severity(severity)
            })
            .collect();
        FileReport::new(DiagnosticService::wrap_diagnostics(path, "", diagnostics, false))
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
        assert_eq!((result.warnings_count(), result.errors_count()), (2, 1));
        assert_eq!(finished.as_deref(), Some("2 1"));
    }

    #[test]
    fn silent_counts_and_finishes_but_renders_no_diagnostic() {
        let (service, batches) = service();
        let mut service = service.with_silent(true).with_max_warnings(Some(0));

        service.report(report(&[(Severity::Warning, "warning"), (Severity::Error, "error")]));
        let (result, finished) = service.finish();

        assert!(batches.lock().expect("batch lock").is_empty());
        assert_eq!((result.warnings_count(), result.errors_count()), (1, 1));
        assert!(result.max_warnings_exceeded());
        assert_eq!(finished.as_deref(), Some("1 1"));
    }

    #[test]
    fn counts_an_unlisted_diagnostic_without_rendering_it() {
        let (mut service, batches) = service();

        service.report(report(&[(Severity::Warning, "listed")]).with_unlisted(Severity::Error));
        service.report(report(&[]).with_unlisted(Severity::Error));
        let (result, _) = service.finish();

        assert_eq!(*batches.lock().expect("batch lock"), [["listed"]]);
        assert_eq!((result.warnings_count(), result.errors_count()), (1, 2));
    }

    #[test]
    fn max_warnings_is_exceeded_only_above_the_threshold() {
        for (max_warnings, exceeded) in [(None, false), (Some(2), false), (Some(1), true)] {
            let (service, _) = service();
            let mut service = service.with_max_warnings(max_warnings);

            service.report(report(&[
                (Severity::Warning, "one"),
                (Severity::Warning, "two"),
                (Severity::Error, "not a warning"),
            ]));

            assert_eq!(service.finish().0.max_warnings_exceeded(), exceeded);
        }
    }
}
