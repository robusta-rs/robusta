use crate::{Error, Severity, reporter::Info};

/// Everything a reporter needs to know about one processed file.
#[derive(Debug)]
pub struct FileReport {
    /// The file's diagnostics, each carrying the source its labels point into.
    diagnostics: Vec<Error>,
    /// In a preview, the severities of the original's diagnostics, which the
    /// run counts in place of the diagnostics the preview leaves.
    found: Option<Vec<Severity>>,
    /// Whether the tool could not process the file, which is also reported on
    /// standard error.
    failure: bool,
}

impl FileReport {
    pub fn new(diagnostics: Vec<Error>) -> Self {
        Self { diagnostics, found: None, failure: false }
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

    /// Add diagnostics that a preview's fixes do not affect, so the run counts
    /// them in either case.
    pub fn add_diagnostics(&mut self, diagnostics: Vec<Error>) {
        if let Some(found) = &mut self.found {
            found.extend(
                diagnostics.iter().map(|diagnostic| diagnostic.severity().unwrap_or_default()),
            );
        }
        self.diagnostics.extend(diagnostics);
    }

    /// Keep only the diagnostics `keep` accepts.
    pub fn retain_diagnostics(&mut self, keep: impl FnMut(&Error) -> bool) {
        self.diagnostics.retain(keep);
    }

    /// Whether the tool could not process the file.
    pub fn is_failure(&self) -> bool {
        self.failure
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use robusta_span::Span;

    use crate::{
        Error, NamedSource, RobustaDiagnostic,
        reporter::{Info, InfoPosition},
    };

    use super::FileReport;

    #[test]
    fn a_report_resolves_each_diagnostic_as_alone() {
        let source = Arc::new(NamedSource::new("A.java", "class A {\r\n  int b;\n}\n".to_owned()));
        let diagnostic = |start, end| -> Error {
            RobustaDiagnostic::error("problem")
                .with_label(Span::new(start, end))
                .with_source_code(Arc::clone(&source))
        };
        let other = RobustaDiagnostic::error("other")
            .with_label(Span::new(2, 3))
            .with_source_code(NamedSource::new("B.java", "a\nbcd".to_owned()));
        let diagnostics = vec![diagnostic(13, 18), diagnostic(0, 5), other, diagnostic(20, 22)];
        let expected: Vec<_> = diagnostics.iter().map(Info::new).collect();

        let report = FileReport::new(diagnostics);

        let infos: Vec<_> = report.infos().collect();
        assert_eq!(format!("{infos:?}"), format!("{expected:?}"));
        assert_eq!(infos[0].start, InfoPosition { line: 2, column: 3 });
    }
}
