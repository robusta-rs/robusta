// Adapted from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/apps/oxlint/src/utils.rs

use std::path::{Component, Path, PathBuf};

/// Normalize a path by removing `.` and resolving `..` components, without
/// touching the filesystem, so symlinks stay unresolved.
pub fn normalize_path<P: AsRef<Path>>(path: P) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.as_ref().components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            _ => result.push(component),
        }
    }
    result
}

/// # Errors
///
/// Returns a message ready to print if the working directory cannot be read.
pub fn working_directory() -> Result<PathBuf, String> {
    std::env::current_dir().map_err(|err| format!("failed to read the working directory: {err}"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::normalize_path;

    #[test]
    fn resolves_dot_components_lexically() {
        assert_eq!(normalize_path(Path::new("/root/./a/../b.java")), Path::new("/root/b.java"));
        assert_eq!(normalize_path(Path::new("/../b.java")), Path::new("/b.java"));
    }
}
