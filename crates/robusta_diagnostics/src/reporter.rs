// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_diagnostics/src/reporter.rs

//! [Reporters](DiagnosticReporter) for rendering diagnostics.

use robusta_span::LabeledSpan;

use crate::{
    Error, FileReport, Severity,
    source_impls::{LineBreaks, floor_char_boundary},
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
#[derive(Default, Debug)]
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

/// What a report format prints for one diagnostic.
///
/// Positions come from the first label. A diagnostic without a label, or whose
/// first label is outside the source, keeps zero coordinates and its message.
#[derive(Debug)]
pub struct Info {
    pub start: InfoPosition,
    pub end: InfoPosition,
    pub filename: String,
    pub message: String,
    pub severity: Severity,
    pub rule_id: Option<String>,
}

/// A one-based line and a one-based column counted in Unicode scalar values.
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct InfoPosition {
    pub line: usize,
    pub column: usize,
}

/// A position in a source. Later positions are found from here instead of from the top of the file.
#[derive(Clone, Copy)]
struct LineCursor<'a> {
    data: &'a [u8],
    /// Never inside a character, or between the CR and the LF of a CRLF.
    offset: usize,
    line: usize,
    line_start: usize,
}

impl<'a> LineCursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0, line: 1, line_start: 0 }
    }

    /// Move to `offset`, which must not be past the end of the source. Only an offset on an earlier
    /// line reads the source from the top again.
    fn seek(self, mut offset: usize) -> Self {
        let data = self.data;
        offset = floor_char_boundary(data, offset);
        if offset > 0 && data[offset - 1] == b'\r' && data.get(offset) == Some(&b'\n') {
            offset -= 1;
        }

        let mut cursor = if offset < self.line_start { Self::new(data) } else { self };
        let unread = cursor.offset.min(offset);
        for line_break in LineBreaks::new(&data[unread..offset]) {
            cursor.line += 1;
            cursor.line_start = unread + line_break.next_line_start();
        }
        cursor.offset = offset;
        cursor
    }

    fn position(&self) -> InfoPosition {
        let column = bytecount::num_chars(&self.data[self.line_start..self.offset]) + 1;
        InfoPosition { line: self.line, column }
    }
}

impl Info {
    pub fn new(diagnostic: &Error) -> Self {
        Self::with_cursor(diagnostic, &mut None)
    }

    /// The [`Info`] of each diagnostic, in order. Prefer this over calling [`Info::new`] for each
    /// one: consecutive diagnostics for the same source share one pass over its lines.
    pub fn from_diagnostics(diagnostics: &[Error]) -> impl Iterator<Item = Self> {
        let mut cursor = None;
        diagnostics.iter().map(move |diagnostic| Self::with_cursor(diagnostic, &mut cursor))
    }

    fn with_cursor<'a>(diagnostic: &'a Error, cursor: &mut Option<LineCursor<'a>>) -> Self {
        let mut start = InfoPosition { line: 0, column: 0 };
        let mut end = InfoPosition { line: 0, column: 0 };
        let mut filename = String::new();
        let message = diagnostic.to_string();
        let severity = diagnostic.severity().unwrap_or_default();
        let rule_id = diagnostic.code().map(|code| code.to_string());

        if let Some(source) = diagnostic.source_code() {
            if let Some(name) = source.name() {
                filename = name.to_string();
            }

            if let Some(span) = diagnostic.labels().first().map(LabeledSpan::span)
                && source.data().get(span.start as usize..span.end as usize).is_some()
            {
                let data = source.data();
                // The cursor borrows its source, so an equal address is the same live source.
                let start_cursor = cursor
                    .filter(|cursor| std::ptr::eq(cursor.data, data))
                    .unwrap_or_else(|| LineCursor::new(data))
                    .seek(span.start as usize);
                // Continue from the start: the next diagnostic may be inside this one.
                *cursor = Some(start_cursor);
                start = start_cursor.position();
                end = start_cursor.seek(span.end as usize).position();
            }
        }

        Self { start, end, filename, message, severity, rule_id }
    }
}

#[cfg(test)]
mod test {
    use std::sync::Arc;

    use robusta_span::Span;

    use crate::{Error, NamedSource, RobustaDiagnostic, SourceCode};

    use super::{Info, InfoPosition};

    fn position(line: usize, column: usize) -> InfoPosition {
        InfoPosition { line, column }
    }

    #[test]
    fn includes_source_name_for_unlabelled_diagnostic() {
        let error: Error = RobustaDiagnostic::error("Something went wrong")
            .with_source_code(NamedSource::new("File.java", String::new()));

        let info = Info::new(&error);

        assert_eq!(info.filename, "File.java");
        assert_eq!(info.message, "Something went wrong");
        assert_eq!(info.start, position(0, 0));
    }

    #[test]
    fn resolves_both_ends_of_the_first_label() {
        let source = "class A {\n    int b;\n}\n";
        let error: Error = RobustaDiagnostic::error("problem")
            .with_labels([
                Span::new(14, 20).label("problem here"),
                Span::new(0, 5).primary_label("related"),
            ])
            .with_error_code("demo")
            .with_source_code(NamedSource::new("A.java", source.to_owned()));

        let info = Info::new(&error);

        assert_eq!((info.start, info.end), (position(2, 5), position(2, 11)));
        assert_eq!(info.rule_id.as_deref(), Some("demo"));
    }

    #[test]
    fn a_label_outside_the_source_has_no_position() {
        for (start, end) in [(10, 11), (6, 50), (40, 50)] {
            let error: Error = RobustaDiagnostic::error("problem")
                .with_label(Span::new(start, end))
                .with_source_code(NamedSource::new("A.java", "class A {}"));

            let info = Info::new(&error);

            assert_eq!((info.start, info.end), (position(0, 0), position(0, 0)), "{start}..{end}");
            assert_eq!(info.message, "problem");
        }
    }

    /// Reads from the top for every offset. Returns the line and the column.
    fn direct_scan(source: &str, offset: usize) -> (usize, usize) {
        let is_crlf = |index: usize| source.as_bytes()[index..].starts_with(b"\r\n");
        let offset = source.floor_char_boundary(offset);
        let offset = if offset > 0 && is_crlf(offset - 1) { offset - 1 } else { offset };
        let (mut line, mut column) = (1, 1);
        for (index, character) in source[..offset].char_indices() {
            if character == '\n' || (character == '\r' && !is_crlf(index)) {
                (line, column) = (line + 1, 1);
            } else {
                column += 1;
            }
        }
        (line, column)
    }

    #[test]
    fn shared_line_lookup_matches_direct_scan() {
        // Every source has the same name, and the last two also have the same length.
        let sources = [
            "",
            "\n",
            "\r\n",
            "no line break",
            "\n\na\nbc\n\n",
            "a\r\nbc\r\n\r\nd",
            "a\rbc\r\rd\r",
            "a\n\r\nb\r\r\nc\n\rd\r\n",
            "\u{feff}\u{e9}\r\n\u{1f980}\n\u{306d}\r\u{2028}x",
            "one\ntwo\r\nthree\n",
            "one two\r\rthree\n",
        ]
        .map(|text| Arc::new(NamedSource::new("File.java", text)));

        // Every range in every source: by start, then by end, so later lines come first too.
        let mut labels = vec![];
        for (index, source) in sources.iter().enumerate() {
            let len = source.data().len();
            let ranges = (0..=len).flat_map(|a| (0..=len).map(move |b| (a, b)));
            labels.extend(ranges.clone().filter(|(a, b)| a <= b).map(|(a, b)| (index, a, b)));
            labels.extend(ranges.filter(|(a, b)| a >= b).map(|(a, b)| (index, b, a)));
        }
        let reversed = labels.iter().copied().rev().collect::<Vec<_>>();
        // Jumps between sources and lines on every step.
        let scattered =
            (0..labels.len()).map(|i| labels[i * 7919 % labels.len()]).collect::<Vec<_>>();

        for labels in [labels, reversed, scattered] {
            let errors = labels
                .iter()
                .map(|&(index, start, end)| {
                    let span =
                        Span::new(u32::try_from(start).unwrap(), u32::try_from(end).unwrap());
                    RobustaDiagnostic::error("Something went wrong")
                        .with_label(span)
                        .with_source_code(Arc::clone(&sources[index]))
                })
                .collect::<Vec<Error>>();

            let mut infos = Info::from_diagnostics(&errors);
            for ((index, start, end), error) in labels.into_iter().zip(&errors) {
                let text = std::str::from_utf8(sources[index].data()).unwrap();
                let expected = (direct_scan(text, start), direct_scan(text, end));
                for info in [infos.next().unwrap(), Info::new(error)] {
                    assert_eq!(
                        ((info.start.line, info.start.column), (info.end.line, info.end.column)),
                        expected,
                        "source {text:?}, label {start}..{end}"
                    );
                }
            }
            assert!(infos.next().is_none());
        }
    }
}
