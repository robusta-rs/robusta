// Adapted from https://github.com/oxc-project/oxc/blob/ee7d14d6c40d03b0f287bc66834bdf4ec95167ca/apps/oxfmt/src/core/global_ignore.rs

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ignore::gitignore::{Gitignore, GitignoreBuilder};

use crate::gitignore;

/// The run's `--ignore-path` files and `--ignore-pattern` arguments.
///
/// Each ignore file is a gitignore list rooted at its own directory, and the
/// patterns form one more list. A path is ignored when any list ignores it, so
/// a `!` pattern re-includes only what its own list excluded. The walk applies
/// Git's own ignore files separately, so a `!` here never widens it past them.
#[derive(Clone, Debug, Default)]
pub struct IgnoreMatcher {
    matchers: Arc<[Gitignore]>,
}

impl IgnoreMatcher {
    /// Load the run's ignore files and compile its patterns.
    ///
    /// Relative ignore paths resolve against `root`, and the patterns are
    /// rooted at it: the invocation directory, or the configuration directory
    /// for a configuration's `ignore-patterns`.
    ///
    /// # Errors
    ///
    /// Returns an I/O error for the first ignore path that is absent, not a
    /// file, unreadable, or malformed, or the first pattern the gitignore
    /// syntax cannot express.
    pub fn new(paths: &[PathBuf], patterns: &[String], root: &Path) -> io::Result<Self> {
        let mut matchers = Self::load_files(paths, root)?;
        if !patterns.is_empty() {
            matchers.push(Self::compile_patterns(patterns, root)?);
        }
        Ok(Self { matchers: Arc::from(matchers) })
    }

    fn load_files(paths: &[PathBuf], root: &Path) -> io::Result<Vec<Gitignore>> {
        let mut matchers = Vec::with_capacity(paths.len() + 1);
        for path in paths {
            let absolute = normalize_absolute_path(path, root);
            let metadata = std::fs::metadata(&absolute).map_err(|err| {
                io::Error::new(err.kind(), format!("ignore file {}: {err}", path.display()))
            })?;
            if !metadata.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("ignore file {} is not a file", path.display()),
                ));
            }
            let root = absolute.parent().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("ignore file {} has no parent directory", path.display()),
                )
            })?;
            let parse_error = |error: String| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("failed to parse ignore file {}: {error}", path.display()),
                )
            };
            let contents = std::fs::read_to_string(&absolute)
                .map_err(|error| parse_error(error.to_string()))?;
            let mut builder = GitignoreBuilder::new(root);
            gitignore::lines(&contents)
                .try_for_each(|line| gitignore::add_line(&mut builder, line))
                .map_err(parse_error)?;
            let matcher = builder.build().map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("failed to build ignore file {}: {error}", path.display()),
                )
            })?;
            matchers.push(matcher);
        }
        Ok(matchers)
    }

    /// Compile the command-line patterns into one matcher, once per run, so
    /// the traversal filter and the explicit-path check share it instead of
    /// rebuilding the glob set per candidate path.
    fn compile_patterns(patterns: &[String], root: &Path) -> io::Result<Gitignore> {
        let mut builder = GitignoreBuilder::new(root);
        for pattern in patterns {
            gitignore::add_line(&mut builder, pattern).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("failed to parse ignore pattern {pattern}: {error}"),
                )
            })?;
        }
        builder.build().map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("failed to build ignore patterns: {error}"),
            )
        })
    }

    /// Return whether any of the run's ignore files or its pattern list
    /// excludes a path.
    ///
    /// With `check_ancestors`, a path below a directory that a list excludes
    /// is excluded too, even if the same list re-includes the path itself. A
    /// walk descends top-down and prunes excluded directories, so it checks
    /// only the path itself.
    pub fn is_ignored(&self, path: &Path, is_dir: bool, check_ancestors: bool) -> bool {
        self.matchers.iter().any(|matcher| {
            if check_ancestors {
                matches_with_ancestors(matcher, path, is_dir)
            } else {
                is_ignored_by(matcher, path, is_dir)
            }
        })
    }
}

/// Whether one list excludes a path, or a directory above it below the list's
/// root.
///
/// As in Git, a negated pattern cannot re-include a path below a directory its
/// list excludes, which gives the same result as a top-down walk.
fn matches_with_ancestors(matcher: &Gitignore, path: &Path, is_dir: bool) -> bool {
    let root = matcher.path();
    is_ignored_by(matcher, path, is_dir)
        || path
            .ancestors()
            .skip(1)
            .take_while(|ancestor| *ancestor != root && ancestor.starts_with(root))
            .any(|ancestor| is_ignored_by(matcher, ancestor, true))
}

fn is_ignored_by(matcher: &Gitignore, path: &Path, is_dir: bool) -> bool {
    gitignore::decision(matcher, path, is_dir) == Some(true)
}

fn normalize_absolute_path(path: &Path, root: &Path) -> PathBuf {
    use std::path::Component;

    let absolute = if path.is_absolute() { path.to_path_buf() } else { root.join(path) };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component),
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::IgnoreMatcher;

    #[test]
    fn malformed_explicit_ignore_file_is_rejected() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let ignore_path = temp.path().join("robusta.ignore");
        std::fs::write(&ignore_path, "Open[.java\n").expect("write ignore file");

        let error = IgnoreMatcher::new(&[ignore_path], &[], temp.path())
            .expect_err("ignore must be invalid");

        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("failed to parse ignore file"));
    }

    #[test]
    fn command_line_patterns_exclude_an_explicit_file_through_its_parent() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let nested = temp.path().join("src/generated/Nested.java");
        std::fs::create_dir_all(nested.parent().expect("source has parent"))
            .expect("create generated directory");
        std::fs::write(&nested, "class Nested {}").expect("write nested source");
        let patterns = [String::from("generated/")];
        let matcher =
            IgnoreMatcher::new(&[], &patterns, temp.path()).expect("compile ignore patterns");

        assert!(matcher.is_ignored(&nested, false, true));
        assert!(!matcher.is_ignored(&nested, false, false));
    }

    #[test]
    fn excluded_ancestors_override_negated_paths() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let ignore_path = temp.path().join("robusta.ignore");
        for (file_patterns, cli_patterns) in [
            ("", vec!["vendor/", "!vendor/Kept.java", "!vendor/sub/"]),
            ("vendor/\n!vendor/Kept.java\n!vendor/sub/\n", vec![]),
            ("vendor/\n", vec!["!vendor/Kept.java", "!vendor/sub/"]),
        ] {
            std::fs::write(&ignore_path, file_patterns).expect("write ignore file");
            let patterns: Vec<_> = cli_patterns.into_iter().map(String::from).collect();
            let matcher =
                IgnoreMatcher::new(std::slice::from_ref(&ignore_path), &patterns, temp.path())
                    .expect("compile ignore inputs");

            for (relative, is_dir) in
                [("vendor/Kept.java", false), ("vendor/sub", true), ("vendor/sub/X.java", false)]
            {
                let path = temp.path().join(relative);
                assert!(
                    matcher.is_ignored(&path, is_dir, true),
                    "{file_patterns:?} {patterns:?} {relative}"
                );
            }
        }

        let root = temp.path().join("vendor");
        std::fs::create_dir_all(&root).expect("create matcher root");
        let ignore_path = root.join("robusta.ignore");
        std::fs::write(&ignore_path, "sub/\n").expect("write ignore file");
        let patterns = [String::from("*"), String::from("!vendor/"), String::from("!vendor/**")];
        let matcher = IgnoreMatcher::new(&[], &patterns, temp.path()).expect("compile patterns");
        assert!(!matcher.is_ignored(&root.join("sub/X.java"), false, true));

        // Each list checks ancestors on its own: the pattern list's `!` does
        // not cancel the ignore file's `sub/`.
        let matcher = IgnoreMatcher::new(&[ignore_path], &patterns, temp.path())
            .expect("compile ignore inputs");
        assert!(matcher.is_ignored(&root.join("sub/X.java"), false, true));
        let outside =
            temp.path().parent().expect("temporary directory has parent").join("Outside.java");
        assert!(!matcher.is_ignored(&outside, false, true));
    }

    #[test]
    fn command_line_patterns_do_not_reach_outside_their_root() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let outside = temp.path().join("Outside.java");
        std::fs::write(&outside, "class Outside {}").expect("write outside source");
        let root = temp.path().join("root");
        std::fs::create_dir_all(&root).expect("create pattern root");
        let patterns = [String::from("*.java")];
        let matcher = IgnoreMatcher::new(&[], &patterns, &root).expect("compile ignore patterns");

        assert!(!matcher.is_ignored(&outside, false, true));
    }

    #[test]
    fn malformed_command_line_pattern_is_rejected() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let patterns = [String::from("[")];

        let error =
            IgnoreMatcher::new(&[], &patterns, temp.path()).expect_err("pattern must be invalid");

        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("failed to parse ignore pattern ["));
    }
}
