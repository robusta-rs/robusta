use crate::{Error, Severity};

/// Everything a reporter needs to know about one processed file.
#[derive(Debug, Default)]
pub struct FileReport {
    /// The file's diagnostics, each carrying the source its labels point into.
    diagnostics: Vec<Error>,
    /// The severity of a diagnostic the run counts without rendering it.
    unlisted: Option<Severity>,
    /// Whether the tool could not process the file, which is also reported on
    /// standard error.
    failure: bool,
}

impl FileReport {
    pub fn new(diagnostics: Vec<Error>) -> Self {
        Self { diagnostics, unlisted: None, failure: false }
    }

    /// Count one more diagnostic, of severity `unlisted`, without rendering it.
    #[must_use]
    pub fn with_unlisted(mut self, unlisted: Severity) -> Self {
        self.unlisted = Some(unlisted);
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

    /// The severities the run counts for this file.
    pub fn counted(&self) -> impl Iterator<Item = Severity> + '_ {
        self.diagnostics
            .iter()
            .map(|diagnostic| diagnostic.severity().unwrap_or_default())
            .chain(self.unlisted)
    }

    pub fn add_diagnostics(&mut self, diagnostics: Vec<Error>) {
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
