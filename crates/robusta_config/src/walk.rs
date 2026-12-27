// Adapted from https://github.com/oxc-project/oxc/blob/d1dbd7187a33c743ba7ec7d6210fc4c09ad1e960/crates/oxc_config/src/walk.rs

use std::path::Path;

use crate::repository_rules::RepositoryRules;

/// The Git ignore rules for a walk from `root`, or `None` when they exclude the
/// root itself.
pub fn walk_rules(root: &Path) -> Option<RepositoryRules> {
    (!is_gitignored(root)).then(|| RepositoryRules::new(root))
}

/// Whether Git ignore rules exclude a path or its ancestors below the repository boundary.
///
/// A walk never filters its root, and prunes an ignored directory only while
/// descending into it, so a root inside an ignored directory would otherwise
/// be walked.
fn is_gitignored(path: &Path) -> bool {
    let Ok(path) = std::path::absolute(path) else { return false };
    let is_dir = path.symlink_metadata().is_ok_and(|metadata| metadata.is_dir());
    let vcs_root = find_vcs_boundary(&path);
    // Without a repository, rules run up to the filesystem root.
    let base = vcs_root.or_else(|| path.ancestors().last()).unwrap_or(&path);
    if path == base {
        return false;
    }
    let rules = RepositoryRules::default();
    let mut ancestors: Vec<_> =
        path.ancestors().skip(1).take_while(|ancestor| *ancestor != base).collect();
    ancestors.reverse();
    ancestors.into_iter().any(|ancestor| rules.is_ignored(ancestor, true))
        || rules.is_ignored(&path, is_dir)
}

fn find_vcs_boundary(path: &Path) -> Option<&Path> {
    let start = if path.is_file() { path.parent().unwrap_or(path) } else { path };
    start
        .ancestors()
        .find(|directory| directory.join(".git").exists() || directory.join(".jj").exists())
}

#[cfg(test)]
mod tests {
    use super::walk_rules;

    #[test]
    fn a_root_inside_a_gitignored_directory_is_excluded() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let deep = temp.path().join("src/deep/nested");
        std::fs::create_dir_all(temp.path().join(".git")).expect("create repository marker");
        std::fs::create_dir_all(&deep).expect("create ignored directory");
        std::fs::write(temp.path().join("src/.gitignore"), "deep/\n").expect("write gitignore");

        assert!(walk_rules(temp.path()).is_some());
        assert!(walk_rules(&temp.path().join("src")).is_some());
        assert!(walk_rules(&temp.path().join("src/deep")).is_none());
        assert!(walk_rules(&deep).is_none());
    }

    #[test]
    fn a_gitignored_root_is_excluded_without_a_repository() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let ignored = temp.path().join("generated");
        std::fs::create_dir_all(&ignored).expect("create ignored directory");
        std::fs::write(temp.path().join(".gitignore"), "generated\n").expect("write gitignore");

        assert!(walk_rules(&ignored).is_none());
    }
}
