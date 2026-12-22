// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_diagnostics/src/reporter.rs

//! [Reporters](DiagnosticReporter) for rendering diagnostics, and the
//! per-file [`FileReport`] they render.

use std::borrow::Cow;
use std::path::Path;

use robusta_span::Span;

use crate::{Error, Severity, primary_label, source_impls::SpanScanner};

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

/// Everything a reporter needs to know about one processed file.
#[derive(Debug)]
pub struct FileReport {
    /// The display path, already normalized to forward slashes.
    path: String,
    /// Whether the file would be reformatted by the checked-in policy.
    would_reformat: bool,
    /// The file's diagnostics, each carrying the source its labels point into.
    diagnostics: Vec<Error>,
    /// In a preview whose fixes change the file, the severities of the
    /// original's diagnostics, which the run counts in place of the
    /// diagnostics the fixes leave.
    found: Option<Vec<Severity>>,
    /// Whether the tool could not process the file, which reports on standard
    /// error rather than in the run's report.
    failure: bool,
}

impl FileReport {
    pub fn new(display_path: &Path, would_reformat: bool, diagnostics: Vec<Error>) -> Self {
        let path = display_path.to_string_lossy().into_owned();
        FileReport { path, would_reformat, diagnostics, found: None, failure: false }
    }

    /// Count `found`, the severities of the original's diagnostics, in place
    /// of the diagnostics a preview's fixes leave.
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

    pub fn diagnostics(&self) -> &[Error] {
        &self.diagnostics
    }

    /// The [`Info`] of each diagnostic, resolving positions in one forward
    /// scan of each source rather than one scan of its prefix per position.
    pub fn infos(&self) -> impl Iterator<Item = Info> + '_ {
        let mut scanner = None;
        self.diagnostics.iter().map(move |diagnostic| Info::with_scanner(diagnostic, &mut scanner))
    }

    /// The severities the run counts for this file.
    pub fn counted(&self) -> impl Iterator<Item = Severity> + '_ {
        let diagnostics = self.found.is_none().then(|| {
            self.diagnostics.iter().map(|diagnostic| diagnostic.severity().unwrap_or_default())
        });
        self.found.iter().flatten().copied().chain(diagnostics.into_iter().flatten())
    }

    /// Keep only the diagnostics `keep` accepts.
    pub fn retain_diagnostics(&mut self, keep: impl FnMut(&Error) -> bool) {
        self.diagnostics.retain(keep);
    }

    /// Whether the file would be reformatted by the checked-in policy.
    pub fn would_reformat(&self) -> bool {
        self.would_reformat
    }

    /// Whether the tool could not process the file.
    pub fn is_failure(&self) -> bool {
        self.failure
    }

    /// Whether the file has a diagnostic or would be reformatted.
    pub fn is_reportable(&self) -> bool {
        !self.diagnostics.is_empty() || self.would_reformat()
    }
}

/// What a report format prints for one diagnostic.
///
/// Positions come from the primary label, or else the first. A diagnostic
/// without a label, about a file rather than a place in it, keeps zero
/// coordinates and its message.
#[derive(Debug)]
pub struct Info {
    pub start: InfoPosition,
    pub end: InfoPosition,
    pub filename: String,
    pub message: String,
    pub severity: Severity,
    pub rule_id: Option<String>,
    pub help: Option<String>,
}

/// A one-based line and a one-based column counted in Unicode scalar values.
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Clone, Copy)]
pub struct InfoPosition {
    pub line: usize,
    pub column: usize,
}

/// The scanner that indexes `data`: the one in `scanner`, which is replaced
/// unless it already does.
pub fn scanner_for<'s, 'a>(
    scanner: &'s mut Option<SpanScanner<'a>>,
    data: &'a [u8],
) -> &'s mut SpanScanner<'a> {
    scanner.take_if(|scanner| !scanner.is_for(data));
    scanner.get_or_insert_with(|| SpanScanner::new(data, 0, 0))
}

/// The position of `offset` in the source `scanner` indexes, clamped to the
/// source and then back to a character boundary. A line ends at each Java line
/// terminator: `\n`, `\r`, or `\r\n`.
pub fn line_column(scanner: &mut SpanScanner<'_>, offset: usize) -> InfoPosition {
    let data = scanner.input();
    let is_continuation = |byte: u8| byte & 0xC0 == 0x80;
    let mut offset = offset.min(data.len());
    while offset < data.len() && is_continuation(data[offset]) {
        offset -= 1;
    }

    // An offset between `\r` and `\n` stays on the line they end.
    let inside_break = offset > 0 && data[offset - 1] == b'\r' && data.get(offset) == Some(&b'\n');
    let cut = offset - usize::from(inside_break);
    let span = Span::empty(u32::try_from(cut).expect("a clamped offset is within a span's range"));
    let contents = scanner.read_span(span).expect("an offset within the source has a position");
    let line_start = cut - contents.column();
    let column = data[line_start..offset].iter().filter(|&&byte| !is_continuation(byte)).count();
    InfoPosition { line: contents.line() + 1, column: column + 1 }
}

impl Info {
    pub fn new(diagnostic: &Error) -> Self {
        Self::with_scanner(diagnostic, &mut None)
    }

    /// Resolve `diagnostic` with the scanner [`scanner_for`] its source.
    fn with_scanner<'a>(diagnostic: &'a Error, scanner: &mut Option<SpanScanner<'a>>) -> Self {
        let mut start = InfoPosition { line: 0, column: 0 };
        let mut end = InfoPosition { line: 0, column: 0 };
        let mut filename = String::new();

        if let Some(source) = diagnostic.source_code() {
            if let Some(name) = source.name() {
                filename = name.to_string();
            }

            if let Some(label) = primary_label(diagnostic.labels()) {
                let scanner = scanner_for(scanner, source.data());
                let span = label.span();
                start = line_column(scanner, span.start as usize);
                end = line_column(scanner, span.end as usize);
            }
        }

        Self {
            start,
            end,
            filename,
            message: diagnostic.to_string(),
            severity: diagnostic.severity().unwrap_or_default(),
            rule_id: diagnostic.code().map(Cow::into_owned),
            help: diagnostic.help().map(Cow::into_owned),
        }
    }
}

#[cfg(test)]
mod test {
    use std::{path::Path, sync::Arc};

    use robusta_span::Span;

    use crate::{
        Error, NamedSource, RobustaDiagnostic, labeled_span, primary_labeled_span,
        source_impls::SpanScanner,
    };

    use super::{FileReport, Info, InfoPosition};

    fn position(line: usize, column: usize) -> InfoPosition {
        InfoPosition { line, column }
    }

    /// The position of `offset`, resolved with a fresh scanner.
    fn line_column(data: &[u8], offset: usize) -> InfoPosition {
        super::line_column(&mut SpanScanner::new(data, 0, 0), offset)
    }

    #[test]
    fn includes_source_name_for_unlabelled_diagnostic() {
        let error: Error = RobustaDiagnostic::error("Something went wrong", Span::empty(0))
            .with_labels([])
            .with_source_code(NamedSource::new("File.java", String::new()));

        let info = Info::new(&error);

        assert_eq!(info.filename, "File.java");
        assert_eq!(info.message, "Something went wrong");
        assert_eq!(info.start, position(0, 0));
    }

    #[test]
    fn resolves_both_ends_of_the_primary_label() {
        let source = "class A {\n    int b;\n}\n";
        let error: Error = RobustaDiagnostic::error("problem", Span::new(0, 5))
            .with_labels([
                labeled_span(Span::new(0, 5), "related"),
                primary_labeled_span(Span::new(14, 20), "problem here"),
            ])
            .with_error_code("demo")
            .with_help("Fix it.")
            .with_source_code(NamedSource::new("A.java", source.to_owned()));

        let info = Info::new(&error);

        assert_eq!((info.start, info.end), (position(2, 5), position(2, 11)));
        assert_eq!(info.rule_id.as_deref(), Some("demo"));
        assert_eq!(info.help.as_deref(), Some("Fix it."));
    }

    #[test]
    fn counts_java_line_terminators() {
        let source = b"a\nb\r\nc\rd";

        assert_eq!(line_column(source, 0), position(1, 1));
        assert_eq!(line_column(source, 2), position(2, 1));
        assert_eq!(line_column(source, 5), position(3, 1));
        assert_eq!(line_column(source, 7), position(4, 1));
        // Between the `\r` and `\n` of a pair.
        assert_eq!(line_column(source, 4), position(2, 3));
    }

    #[test]
    fn separates_adjacent_terminators() {
        // `\r\n`: one break. `\n\r` and `\n\r\n`: two breaks.
        assert_eq!(line_column(b"a\r\n\r\nb", 5), position(3, 1));
        assert_eq!(line_column(b"a\n\rb", 3), position(3, 1));
        assert_eq!(line_column(b"a\n\r\nb", 4), position(3, 1));
        assert_eq!(line_column(b"\n\n", 2), position(3, 1));
    }

    #[test]
    fn counts_unicode_scalars_as_columns() {
        assert_eq!(line_column("αβx".as_bytes(), 4), position(1, 3));
    }

    /// One scanner serves every offset, in either order, as a fresh one would.
    #[test]
    fn a_reused_scanner_resolves_offsets_in_any_order() {
        for source in ["a\nb\r\nc\rd", "a\r\n\r\nb\n\r\n", "αβ\nγ\r\nδ", ""] {
            let data = source.as_bytes();
            let offsets: Vec<usize> = (0..=data.len() + 1).collect();
            let middle = data.len() / 2;
            let interleaved = offsets.iter().flat_map(|&offset| [offset, middle]).collect();
            for order in [offsets.clone(), offsets.iter().rev().copied().collect(), interleaved] {
                let mut scanner = SpanScanner::new(data, 0, 0);
                for offset in order {
                    assert_eq!(
                        super::line_column(&mut scanner, offset),
                        line_column(data, offset),
                        "source={source:?}, offset={offset}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_report_resolves_each_diagnostic_as_alone() {
        let source = Arc::new(NamedSource::new("A.java", "class A {\r\n  int b;\n}\n".to_owned()));
        let diagnostic = |start, end| -> Error {
            RobustaDiagnostic::error("problem", Span::new(start, end))
                .with_source_code(Arc::clone(&source))
        };
        let other = RobustaDiagnostic::error("other", Span::new(2, 3))
            .with_source_code(NamedSource::new("B.java", "a\nbcd".to_owned()));
        let diagnostics = vec![diagnostic(13, 18), diagnostic(0, 5), other, diagnostic(20, 22)];
        let expected: Vec<_> = diagnostics.iter().map(Info::new).collect();

        let report = FileReport::new(Path::new("A.java"), false, diagnostics);

        let infos: Vec<_> = report.infos().collect();
        assert_eq!(format!("{infos:?}"), format!("{expected:?}"));
        assert_eq!(infos[0].start, position(2, 3));
    }

    #[test]
    fn clamps_invalid_offsets() {
        let source = "é".as_bytes();

        assert_eq!(line_column(source, 1), position(1, 1));
        assert_eq!(line_column(source, usize::MAX), position(1, 2));
    }
}
