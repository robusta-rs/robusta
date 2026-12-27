use std::cell::OnceCell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use ignore::{DirEntry, WalkBuilder, WalkState};
use robusta_config::{RepositoryRules, walk_rules};

use crate::core::global_ignore::IgnoreMatcher;

/// Version-control metadata directories pruned below explicit roots.
pub const PRUNED_TRAVERSAL_DIRS: &[&str] = &[".git", ".hg", ".jj", ".sl", ".svn"];

/// A path a walk starts from, with the Git ignore rules the walk applies.
///
/// The rules are read for the first path checked against the root, and kept
/// for the rest.
pub struct WalkRoot {
    path: PathBuf,
    rules: OnceCell<Option<RepositoryRules>>,
}

impl WalkRoot {
    pub fn new(path: PathBuf) -> Self {
        Self { path, rules: OnceCell::new() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl IgnoreMatcher {
    /// Whether traversal from `root` would exclude the file at `path`,
    /// including a missing one.
    ///
    /// The walk checks its root against the rules up to the root's
    /// repository, then each entry below the root against the rules of the
    /// directories above it, so a nested repository inside an ignored folder
    /// is never reached.
    pub fn is_ignored_by_walk(&self, path: &Path, root: &WalkRoot) -> bool {
        if self.is_ignored(path, false, true) {
            return true;
        }
        let Some(rules) = root.rules.get_or_init(|| walk_rules(&root.path)) else { return true };
        let below_root = |entry: &&Path| entry.starts_with(&root.path) && *entry != root.path;
        (below_root(&path) && rules.is_ignored(path, false))
            || path.ancestors().skip(1).take_while(below_root).any(|parent| {
                is_pruned_path(parent)
                    || parent.symlink_metadata().is_ok_and(|metadata| metadata.is_symlink())
                    || rules.is_ignored(parent, true)
            })
    }
}

/// Collect every `.java` file under `root`, in unspecified order.
///
/// An explicit symlink root is followed; symlinked directories discovered
/// during the walk are not. The first traversal error fails the whole root.
///
/// # Errors
///
/// Returns the first traversal error encountered by the parallel walker.
pub fn collect_java_files(root: &Path, ignore_matcher: &IgnoreMatcher) -> io::Result<Vec<PathBuf>> {
    let Some(rules) = walk_rules(root) else { return Ok(Vec::new()) };

    let ignore_matcher = ignore_matcher.clone();
    let walker = WalkBuilder::new(root)
        // The walker's own ignore filters read a different pattern grammar.
        .standard_filters(false)
        // Use the same thread count as rayon (controlled by `--threads`)
        .threads(rayon::current_num_threads())
        .filter_entry(move |entry| {
            let path = entry.path();
            let is_dir = entry.file_type().is_some_and(|file_type| file_type.is_dir());
            (is_dir || is_java_file(entry))
                && !(is_dir && is_pruned_path(path))
                && !ignore_matcher.is_ignored(path, is_dir, false)
                && !rules.is_ignored(path, is_dir)
        })
        .build_parallel();
    let (sender, receiver) = mpsc::channel();
    walker.run(|| {
        let sender = sender.clone();
        Box::new(move |entry| match entry {
            Ok(entry) => {
                if is_java_file(&entry) && sender.send(Ok(entry.into_path())).is_err() {
                    return WalkState::Quit;
                }
                WalkState::Continue
            }
            Err(err) => {
                let _ = sender.send(Err(err));
                WalkState::Quit
            }
        })
    });
    drop(sender);
    let mut files = Vec::new();
    for result in receiver {
        match result {
            Ok(path) => files.push(path),
            Err(err) => {
                let message = err.to_string();
                return Err(err.into_io_error().unwrap_or_else(|| io::Error::other(message)));
            }
        }
    }
    Ok(files)
}

fn is_pruned_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| PRUNED_TRAVERSAL_DIRS.contains(&name))
}

/// Whether a walked entry is a `.java` regular file, or a symlink to one.
fn is_java_file(entry: &DirEntry) -> bool {
    let Some(file_type) = entry.file_type() else { return false };
    if !is_java_path(entry.path()) {
        return false;
    }
    if file_type.is_symlink() {
        return entry.path().is_file();
    }
    #[expect(
        clippy::filetype_is_file,
        reason = "opening a named pipe or another special file can block forever"
    )]
    let is_file = file_type.is_file();
    is_file
}

/// Whether a file's name makes it Java source.
pub fn is_java_path(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "java")
}

#[cfg(test)]
mod tests {
    use super::{IgnoreMatcher, WalkRoot, collect_java_files};

    #[test]
    fn collects_only_java_files() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let source = temp.path().join("src/Example.java");
        let non_java = temp.path().join("src/README.md");
        std::fs::create_dir_all(source.parent().expect("source has parent"))
            .expect("create source directory");
        std::fs::write(&source, "class Example {}").expect("write Java source");
        std::fs::write(non_java, "readme").expect("write non-Java file");

        let files = collect_java_files(temp.path(), &IgnoreMatcher::default())
            .expect("walk should succeed");

        assert_eq!(files, vec![source]);
    }

    #[cfg(unix)]
    #[test]
    fn collects_only_regular_files_and_symlinks_to_them() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let source = temp.path().join("Example.java");
        std::fs::write(&source, "class Example {}").expect("write Java source");
        let pipe = temp.path().join("Pipe.java");
        let status = std::process::Command::new("mkfifo").arg(&pipe).status().expect("run mkfifo");
        assert!(status.success(), "mkfifo failed");
        std::fs::create_dir(temp.path().join("directory")).expect("create directory");
        for (link, target) in [
            ("Alias.java", "Example.java"),
            ("PipeAlias.java", "Pipe.java"),
            ("DirectoryAlias.java", "directory"),
            ("Dangling.java", "Missing.java"),
            ("Loop.java", "Loop.java"),
        ] {
            std::os::unix::fs::symlink(temp.path().join(target), temp.path().join(link))
                .expect("create symlink");
        }

        let files = walk_sorted(temp.path(), &IgnoreMatcher::default());

        assert_eq!(files, vec![temp.path().join("Alias.java"), source]);
    }

    #[test]
    fn prunes_version_control_directories_below_the_root() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let source = temp.path().join("Example.java");
        std::fs::write(&source, "class Example {}").expect("write Java source");
        for directory in [".git", ".hg", ".jj", ".sl", ".svn"] {
            let metadata = temp.path().join(directory).join("Metadata.java");
            std::fs::create_dir_all(metadata.parent().expect("metadata has parent"))
                .expect("create metadata directory");
            std::fs::write(metadata, "class Metadata {}").expect("write metadata source");
        }

        let files = collect_java_files(temp.path(), &IgnoreMatcher::default())
            .expect("walk should succeed");
        let explicit = collect_java_files(&temp.path().join(".svn"), &IgnoreMatcher::default())
            .expect("walk should succeed");

        assert_eq!(files, vec![source]);
        assert_eq!(explicit, vec![temp.path().join(".svn/Metadata.java")]);
    }

    #[test]
    fn respects_gitignore_without_requiring_a_repository() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let included = temp.path().join("Included.java");
        let ignored = temp.path().join("Ignored.java");
        std::fs::write(&included, "class Included {}").expect("write included source");
        std::fs::write(ignored, "class Ignored {}").expect("write ignored source");
        std::fs::write(temp.path().join(".gitignore"), "Ignored.java\n").expect("write gitignore");

        let files = collect_java_files(temp.path(), &IgnoreMatcher::default())
            .expect("walk should succeed");

        assert_eq!(files, vec![included]);
    }

    #[test]
    fn does_not_read_generic_ignore_files() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let included = temp.path().join("Included.java");
        let ignored = temp.path().join("Ignored.java");
        std::fs::write(&included, "class Included {}").expect("write included source");
        std::fs::write(&ignored, "class Ignored {}").expect("write second source");
        std::fs::write(temp.path().join(".ignore"), "Ignored.java\n")
            .expect("write generic ignore");

        let mut files = collect_java_files(temp.path(), &IgnoreMatcher::default())
            .expect("walk should succeed");
        files.sort();
        let mut expected = vec![included, ignored];
        expected.sort();

        assert_eq!(files, expected);
    }

    fn walk_sorted(root: &std::path::Path, matcher: &IgnoreMatcher) -> Vec<std::path::PathBuf> {
        let mut files = collect_java_files(root, matcher).expect("walk should succeed");
        files.sort();
        files
    }

    #[cfg(unix)]
    #[test]
    fn gitignore_rules_follow_a_symlinked_root_to_its_target() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let target = temp.path().join("repository/source");
        std::fs::create_dir_all(temp.path().join("repository/.git"))
            .expect("create repository marker");
        std::fs::create_dir_all(&target).expect("create target");
        std::fs::write(temp.path().join("repository/.gitignore"), "{a}.java\n")
            .expect("write gitignore");
        std::fs::write(target.join("{a}.java"), "class A {}").expect("write source");
        std::fs::write(target.join("a.java"), "class A {}").expect("write source");
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(&target, &link).expect("create symlink");
        let matcher = IgnoreMatcher::default();

        let files = walk_sorted(&link, &matcher);

        assert_eq!(files, vec![link.join("a.java")]);
        let root = WalkRoot::new(link.clone());
        assert!(matcher.is_ignored_by_walk(&link.join("{a}.java"), &root));
        assert!(!matcher.is_ignored_by_walk(&link.join("a.java"), &root));
    }

    #[test]
    fn parent_gitignore_does_not_cross_repository_boundary() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let repository = temp.path().join("repo");
        std::fs::create_dir_all(repository.join(".git")).expect("create repository marker");
        std::fs::write(temp.path().join(".gitignore"), "Hidden.java\n")
            .expect("write parent gitignore");
        std::fs::write(repository.join(".gitignore"), "Ignored.java\n")
            .expect("write repository gitignore");
        for name in ["Hidden.java", "Outer.java", "repo/Hidden.java", "repo/Ignored.java"] {
            std::fs::write(temp.path().join(name), "class A {}").expect("write Java source");
        }
        let matcher = IgnoreMatcher::default();
        let hidden = repository.join("Hidden.java");
        let root = WalkRoot::new(temp.path().to_path_buf());

        assert!(!matcher.is_ignored_by_walk(&hidden, &root));
        assert!(matcher.is_ignored_by_walk(&repository.join("Ignored.java"), &root));
        assert!(matcher.is_ignored_by_walk(&temp.path().join("Hidden.java"), &root));
        assert_eq!(walk_sorted(&repository, &matcher), vec![hidden.clone()]);
        assert_eq!(
            walk_sorted(temp.path(), &matcher),
            vec![temp.path().join("Outer.java"), hidden]
        );
    }

    #[test]
    fn a_repository_inside_an_ignored_directory_is_out_of_scope_from_outside() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let repository = temp.path().join("vendor/repo");
        std::fs::create_dir_all(temp.path().join(".git")).expect("create repository marker");
        std::fs::create_dir_all(repository.join(".git")).expect("create nested repository");
        std::fs::write(temp.path().join(".gitignore"), "vendor/\n").expect("write gitignore");
        let live = repository.join("Live.java");
        let deleted = repository.join("Gone.java");
        std::fs::write(&live, "class Live {}").expect("write Java source");
        let matcher = IgnoreMatcher::default();

        let files = walk_sorted(temp.path(), &matcher);
        assert!(files.is_empty(), "{files:?}");
        let root = WalkRoot::new(temp.path().to_path_buf());
        assert!(matcher.is_ignored_by_walk(&live, &root));
        assert!(matcher.is_ignored_by_walk(&deleted, &root));
        assert_eq!(walk_sorted(&repository, &matcher), vec![live.clone()]);
        let root = WalkRoot::new(repository);
        assert!(!matcher.is_ignored_by_walk(&live, &root));
        assert!(!matcher.is_ignored_by_walk(&deleted, &root));
    }
}
