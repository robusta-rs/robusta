mod java_files;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
    utils::{normalize_path, working_directory},
};

pub use java_files::PRUNED_TRAVERSAL_DIRS;
use java_files::{WalkRoot, collect_java_files, is_java_path};

/// A file selected for processing, with only the command features resolved
/// from its governing config.
pub struct SelectedFile {
    pub path: PathBuf,
    /// `path` relative to the working directory when it lies below it, and
    /// absolute otherwise, however the input spelled it.
    pub display_path: PathBuf,
    format_options: Option<Arc<Options>>,
    /// The linter for this file's resolved lint config. Files sharing one
    /// resolved config share one linter, so its kind-dispatch buckets are built
    /// once per config rather than once per file.
    linter: Option<Arc<Linter>>,
}

impl SelectedFile {
    /// The formatter options, when the command formats this file.
    pub fn format_options(&self) -> Option<&Options> {
        self.format_options.as_deref()
    }

    /// The linter, when the command lints this file.
    pub fn linter(&self) -> Option<&Linter> {
        self.linter.as_deref()
    }
}

/// The files a command processes and the main configuration's run-wide options.
pub struct Selection {
    pub files: Vec<SelectedFile>,
    pub run_options: RunOptions,
    pub scope: SelectionScope,
}

/// What selects the run's files, retained for deleted baseline paths.
pub struct SelectionScope {
    roots: Vec<WalkRoot>,
    ignore_matcher: IgnoreMatcher,
    configs: ConfigScopes,
    /// Configuration errors already reported, so each is reported once.
    reported: FxHashSet<String>,
}

impl SelectionScope {
    fn new(roots: Vec<PathBuf>, ignore_matcher: IgnoreMatcher, configs: ConfigScopes) -> Self {
        Self {
            roots: roots.into_iter().map(WalkRoot::new).collect(),
            ignore_matcher,
            configs,
            reported: FxHashSet::default(),
        }
    }

    fn select(&mut self, out: &mut Output, path: &Path) -> Result<Option<SelectedPolicy>, ()> {
        self.configs.select(path).map_err(|message| {
            if self.reported.insert(message.clone()) {
                out.stderr_line(&message);
            }
        })
    }

    /// Whether a deleted `path` is in the run's lint scope: under a root, not
    /// excluded, and given a linter by its configuration. Its name is not checked,
    /// so a baseline entry for a deleted file can be pruned whatever it was called.
    pub fn lints(&mut self, out: &mut Output, path: &Path) -> Result<bool, ()> {
        if !self.roots.iter().any(|root| {
            path.starts_with(root.path()) && !self.ignore_matcher.is_ignored_by_walk(path, root)
        }) {
            return Ok(false);
        }
        self.select(out, path).map(|policy| policy.is_some_and(|policy| policy.linter.is_some()))
    }
}

/// Build the presentation-only path with forward-slash separators.
///
/// `display_path` is distinct from `path`, the native path used for all real
/// filesystem I/O; nothing performs structural path operations on it — every
/// consumer renders it with `.display()` or `to_string_lossy()`. Normalizing
/// its separators to `/` once, at construction, makes every downstream emission
/// (`--list-different`, diff headers, error lines, and the file names in every
/// report) byte-identical across platforms.
///
/// `\` separates components only on Windows. Elsewhere it is part of a file name.
pub fn display_path(path: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().cow_replace('\\', "/").into_owned())
    } else {
        path.to_path_buf()
    }
}

/// Build the run's one ignore matcher from its ignore files and patterns.
/// Every candidate path reaches this matcher, so the patterns bind explicit
/// file arguments and traversed entries alike.
pub fn ignore_matcher(
    out: &mut Output,
    ignore_options: &IgnoreOptions,
) -> Result<IgnoreMatcher, ()> {
    let invocation_root = working_directory().map_err(|message| out.stderr_line(&message))?;
    IgnoreMatcher::new(
        &ignore_options.ignore_path,
        &ignore_options.ignore_pattern,
        &invocation_root,
    )
    .map_err(|err| {
        out.stderr_line(&err.to_string());
    })
}

pub fn selected_files(
    out: &mut Output,
    paths: &[PathBuf],
    config_options: &ConfigOptions,
    ignore_matcher: &IgnoreMatcher,
    no_error_on_unmatched_pattern: bool,
    features: SelectionFeatures,
    filters: &[LintFilter],
) -> Result<Selection, ()> {
    // An omitted positional path means the current working directory. Keep the
    // fallback at the selection boundary so it follows the exact same config
    // discovery and `ignore-patterns` path as an explicit `.`.
    let default_path = PathBuf::from(".");
    let paths = if paths.is_empty() { std::slice::from_ref(&default_path) } else { paths };
    let mut failed = false;
    let working_directory = working_directory().map_err(|message| out.stderr_line(&message))?;
    let configs = load_configs(out, &working_directory, config_options, features, filters)?;
    let roots = paths.iter().map(|path| normalize_path(working_directory.join(path))).collect();
    let mut scope = SelectionScope::new(roots, ignore_matcher.clone(), configs);
    let mut candidates = Vec::new();
    for (path, root) in paths.iter().zip(&scope.roots) {
        match collect_candidate_files(root.path(), ignore_matcher) {
            Ok(files) => candidates.extend(files),
            Err(err) => {
                out.stderr_line(&format!("{}: {err}", path.display()));
                failed = true;
            }
        }
    }
    // Reports go through the files in path order, and overlapping inputs select
    // each file once. Candidate paths are normalized, so equivalent spellings
    // are equal.
    candidates.sort();
    candidates.dedup();

    let mut files = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        match select_file(out, candidate, &working_directory, &mut scope) {
            Ok(file) => files.extend(file),
            Err(()) => failed = true,
        }
    }

    if failed {
        Err(())
    } else if files.is_empty() && !no_error_on_unmatched_pattern {
        out.stderr_line(
            "Expected at least one target file. All matched files may have been excluded by ignore rules.",
        );
        Err(())
    } else {
        Ok(Selection { files, run_options: scope.configs.run_options(), scope })
    }
}

/// Select the virtual path of a document read from standard input. It is
/// resolved like a selected file, but never read from disk, so the result is
/// empty when its configuration excludes it.
pub fn stdin_file(
    out: &mut Output,
    path: &Path,
    config_options: &ConfigOptions,
    features: SelectionFeatures,
    filters: &[LintFilter],
) -> Result<Selection, ()> {
    let working_directory = working_directory().map_err(|message| out.stderr_line(&message))?;
    let absolute = normalize_path(working_directory.join(path));
    let configs = load_configs(out, &working_directory, config_options, features, filters)?;
    let mut scope = SelectionScope::new(vec![absolute.clone()], IgnoreMatcher::default(), configs);
    let files = select_file(out, absolute, &working_directory, &mut scope)?.into_iter().collect();
    Ok(Selection { files, run_options: scope.configs.run_options(), scope })
}

fn load_configs(
    out: &mut Output,
    working_directory: &Path,
    config_options: &ConfigOptions,
    features: SelectionFeatures,
    filters: &[LintFilter],
) -> Result<ConfigScopes, ()> {
    ConfigScopes::load(
        working_directory,
        config_options.config.as_deref(),
        config_options.use_nested_configs(),
        features,
        filters,
    )
    .map_err(|message| out.stderr_line(&message))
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
        // Use the same thread count as rayon (controlled by `--threads`)
        let threads = rayon::current_num_threads();
        return collect_java_files(path, ignore_matcher, threads);
    }
    Ok(Vec::new())
}

fn select_file(
    out: &mut Output,
    path: PathBuf,
    working_directory: &Path,
    scope: &mut SelectionScope,
) -> Result<Option<SelectedFile>, ()> {
    let Some(policy) = scope.select(out, &path)? else {
        return Ok(None);
    };
    let display_path = display_path(path.strip_prefix(working_directory).unwrap_or(&path));
    Ok(Some(SelectedFile {
        path,
        display_path,
        format_options: policy.format_options,
        linter: policy.linter,
    }))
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
