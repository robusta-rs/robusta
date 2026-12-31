mod java_files;

use std::io;
use std::path::{Path, PathBuf};

use cow_utils::CowUtils;
use robusta_formatter::Options;
use robusta_linter::{LintFilter, Linter, RunOptions};
use rustc_hash::FxHashSet;

use crate::{
    command::{ConfigOptions, IgnoreOptions},
    core::{
        config::{ConfigScopes, SelectedPolicy, SelectionFeatures},
        global_ignore::IgnoreMatcher,
    },
    output::Output,
    utils::normalize_path,
};

pub use java_files::PRUNED_TRAVERSAL_DIRS;
use java_files::{WalkRoot, collect_config_directories, collect_java_files, is_java_path};

/// A file selected for processing, with only the command features resolved
/// from its governing config.
pub struct SelectedFile {
    pub path: PathBuf,
    /// `path` relative to the working directory when it lies below it, and
    /// absolute otherwise, however the input spelled it.
    pub display_path: PathBuf,
    policy: SelectedPolicy,
}

impl SelectedFile {
    /// The formatter options, when the command formats this file.
    pub fn format_options(&self) -> Option<&Options> {
        self.policy.format_options.as_deref()
    }

    /// The linter, when the command lints this file.
    pub fn linter(&self) -> Option<&Linter> {
        self.policy.linter.as_deref()
    }
}

/// What selects the run's files, retained for deleted baseline paths.
pub struct SelectionScope {
    working_directory: PathBuf,
    roots: Vec<WalkRoot>,
    /// One matcher for the whole run, so the patterns bind explicit file
    /// arguments and traversed entries alike.
    ignore_matcher: IgnoreMatcher,
    configs: ConfigScopes,
    /// Configuration errors already reported, so each is reported once.
    reported: FxHashSet<String>,
}

impl SelectionScope {
    /// Load the main configuration and the ignore lists of a run in
    /// `working_directory`, an absolute path.
    ///
    /// # Errors
    ///
    /// Returns a message ready to print if one of them is invalid.
    pub fn load(
        working_directory: PathBuf,
        config_options: &ConfigOptions,
        ignore_options: &IgnoreOptions,
        features: SelectionFeatures,
        filters: &[LintFilter],
    ) -> Result<Self, String> {
        let ignore_matcher = IgnoreMatcher::new(
            &ignore_options.ignore_path,
            &ignore_options.ignore_pattern,
            &working_directory,
        )
        .map_err(|err| err.to_string())?;
        let configs = ConfigScopes::load(
            &working_directory,
            config_options.config.as_deref(),
            config_options.use_nested_configs(),
            features,
            filters,
        )?;
        Ok(Self {
            working_directory,
            roots: Vec::new(),
            ignore_matcher,
            configs,
            reported: FxHashSet::default(),
        })
    }

    /// Load the scope of `format` and `lint` run in `directory`, an absolute
    /// path, without paths, for a caller that selects one file at a time.
    /// Unless `is_recursive`, that caller selects only files directly in it.
    ///
    /// Also returns the error of each invalid configuration file that governs a
    /// file the caller can select.
    pub fn load_directory(
        directory: PathBuf,
        is_recursive: bool,
        config_options: &ConfigOptions,
    ) -> (Self, Vec<String>) {
        let features = SelectionFeatures::CHECK;
        let config = config_options.config.as_deref();
        let use_nested = config_options.use_nested_configs();
        let configs = ConfigScopes::load(&directory, config, use_nested, features, &[])
            .unwrap_or_else(|err| {
                ConfigScopes::with_invalid_main(&directory, config, use_nested, features, err)
            });
        let mut scope = Self {
            roots: vec![WalkRoot::new(directory.clone())],
            working_directory: directory.clone(),
            ignore_matcher: IgnoreMatcher::default(),
            configs,
            reported: FxHashSet::default(),
        };

        let mut directories = vec![directory];
        if is_recursive && use_nested {
            directories.extend(collect_config_directories(&directories[0], &scope.ignore_matcher));
        }
        let mut errors = Vec::new();
        for directory in directories {
            let loaded = scope.configs.preload(&directory);
            if let Err(Some(message)) = scope.report_once(loaded) {
                errors.push(message);
            }
        }
        (scope, errors)
    }

    /// The main configuration's run-wide options.
    pub fn run_options(&self) -> RunOptions {
        self.configs.run_options()
    }

    /// Select the Java files at and below `paths`, each once and in path order.
    pub fn select_files(
        &mut self,
        out: &mut Output,
        paths: &[PathBuf],
    ) -> Result<Vec<SelectedFile>, ()> {
        // An omitted positional path means the current working directory. Keep the
        // fallback at the selection boundary so it follows the exact same config
        // discovery and `ignore-patterns` path as an explicit `.`.
        let default_path = PathBuf::from(".");
        let paths = if paths.is_empty() { std::slice::from_ref(&default_path) } else { paths };
        let mut failed = false;
        let mut candidates = Vec::new();
        for path in paths {
            let root = normalize_path(self.working_directory.join(path));
            match collect_candidate_files(&root, &self.ignore_matcher) {
                Ok(files) => candidates.extend(files),
                Err(err) => {
                    out.stderr_line(&format!("{}: {err}", path.display()));
                    failed = true;
                }
            }
            self.roots.push(WalkRoot::new(root));
        }
        // Reports go through the files in path order, and overlapping inputs select
        // each file once. Candidate paths are normalized, so equivalent spellings
        // are equal.
        candidates.sort();
        candidates.dedup();

        let mut files = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            match self.select(out, candidate) {
                Ok(file) => files.extend(file),
                Err(()) => failed = true,
            }
        }
        if failed { Err(()) } else { Ok(files) }
    }

    /// Select the virtual path of a document read from standard input. It is
    /// resolved like a selected file, but never read from disk, so the result is
    /// empty when its configuration excludes it.
    pub fn select_stdin(&mut self, out: &mut Output, path: &Path) -> Result<Vec<SelectedFile>, ()> {
        let path = normalize_path(self.working_directory.join(path));
        Ok(self.select(out, path)?.into_iter().collect())
    }

    fn select(&mut self, out: &mut Output, path: PathBuf) -> Result<Option<SelectedFile>, ()> {
        Ok(self.policy(out, &path)?.map(|policy| self.selected_file(path, policy)))
    }

    fn selected_file(&self, path: PathBuf, policy: SelectedPolicy) -> SelectedFile {
        let display_path =
            display_path(path.strip_prefix(&self.working_directory).unwrap_or(&path));
        SelectedFile { path, display_path, policy }
    }

    fn policy(&mut self, out: &mut Output, path: &Path) -> Result<Option<SelectedPolicy>, ()> {
        let policy = self.configs.select(path);
        self.report_once(policy).map_err(|message| {
            if let Some(message) = message {
                out.stderr_line(&message);
            }
        })
    }

    /// Replace a configuration's error with `None` once it has been returned.
    fn report_once<T>(&mut self, result: Result<T, String>) -> Result<T, Option<String>> {
        result.map_err(|message| self.reported.insert(message.clone()).then_some(message))
    }

    /// Whether a walk of a root reaches `path`, whatever its name.
    fn is_walked(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| {
            path.starts_with(root.path()) && !self.ignore_matcher.is_ignored_by_walk(path, root)
        })
    }

    /// Whether a deleted `path` is in the run's lint scope: under a root, not
    /// excluded, and given a linter by its configuration. Its name is not checked,
    /// so a baseline entry for a deleted file can be pruned whatever it was called.
    pub fn lints(&mut self, out: &mut Output, path: &Path) -> Result<bool, ()> {
        if !self.is_walked(path) {
            return Ok(false);
        }
        self.policy(out, path).map(|policy| policy.is_some_and(|policy| policy.linter.is_some()))
    }

    /// Select the file at `path`, which need not be on disk, for `features` of
    /// those the scope was loaded for, or `None` if the run does not reach it.
    ///
    /// # Errors
    ///
    /// Returns the error of an invalid configuration file governing `path`, unless
    /// it was reported before. The file is then selected without a policy.
    pub fn select_file(
        &mut self,
        path: PathBuf,
        features: SelectionFeatures,
    ) -> Result<Option<SelectedFile>, String> {
        if !is_java_path(&path) || !self.is_walked(&path) {
            return Ok(None);
        }
        self.select_virtual_file(path, features)
    }

    /// Select the virtual `path` of a document that is not a file, as
    /// [`select_file`](Self::select_file) does, except that no `.gitignore` applies.
    pub fn select_virtual_file(
        &mut self,
        path: PathBuf,
        features: SelectionFeatures,
    ) -> Result<Option<SelectedFile>, String> {
        let policy = self.configs.select_for(&path, features);
        let policy = match self.report_once(policy) {
            Ok(policy) => policy,
            Err(None) => Some(SelectedPolicy::default()),
            Err(Some(message)) => return Err(message),
        };
        Ok(policy.map(|policy| self.selected_file(path, policy)))
    }
}

/// Build the presentation-only path, with `/` between components on every
/// platform. Only what a run prints uses it; files are read through `path`.
///
/// `\` separates components only on Windows. Elsewhere it is part of a file name.
pub fn display_path(path: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().cow_replace('\\', "/").into_owned())
    } else {
        path.to_path_buf()
    }
}

fn collect_candidate_files(
    path: &Path,
    ignore_matcher: &IgnoreMatcher,
) -> io::Result<Vec<PathBuf>> {
    let metadata = std::fs::metadata(path)?;
    if ignore_matcher.is_ignored(path, metadata.is_dir(), true) {
        return Ok(Vec::new());
    }
    if metadata.is_file() && is_java_path(path) {
        return Ok(vec![path.to_path_buf()]);
    }
    if metadata.is_dir() {
        return collect_java_files(path, ignore_matcher);
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_path_rewrites_backslashes_only_where_they_separate() {
        let expected = if cfg!(windows) { "src/nested/File.java" } else { r"src\nested\File.java" };
        let normalized = display_path(Path::new(r"src\nested\File.java"));
        assert_eq!(normalized.to_string_lossy(), expected);
    }

    #[test]
    fn display_path_leaves_forward_slashes_unchanged() {
        let normalized = display_path(Path::new("src/nested/File.java"));
        assert_eq!(normalized.to_string_lossy(), "src/nested/File.java");
    }
}
