use std::path::{Path, PathBuf};

pub const CONFIG_FILE_NAME: &str = "robusta.yaml";

// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_config/src/discovery.rs
/// Find `robusta.yaml` directly inside `directory`.
///
/// Most directories have no config, so `directory` is listed only when the path
/// is a file. The listing holds the name as it is on disk, so a differently
/// cased name on a case-insensitive file system is not a config.
///
/// Symlinks are followed. Directories and dangling symlinks are skipped, and so
/// is a config in a directory that cannot be listed.
pub fn find_config(directory: &Path) -> Option<PathBuf> {
    let path = directory.join(CONFIG_FILE_NAME);
    if !path.is_file() {
        return None;
    }
    let mut entries = std::fs::read_dir(directory).ok()?.flatten();
    entries.any(|entry| entry.file_name() == CONFIG_FILE_NAME).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::find_config;

    #[test]
    fn a_directory_named_like_the_file_is_not_a_hit() {
        let temp = tempfile::tempdir().expect("create temp directory");
        std::fs::create_dir(temp.path().join("robusta.yaml")).expect("create decoy directory");

        assert_eq!(find_config(temp.path()), None);
    }

    #[test]
    fn a_differently_cased_name_is_not_a_hit() {
        let temp = tempfile::tempdir().expect("create temp directory");
        std::fs::write(temp.path().join("Robusta.YAML"), "").expect("write config");

        assert_eq!(find_config(temp.path()), None);
    }

    #[cfg(unix)]
    #[test]
    fn follows_symlinks_and_skips_dangling_ones() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let link = temp.path().join("robusta.yaml");
        let target = temp.path().join("shared.yaml");
        std::os::unix::fs::symlink(&target, &link).expect("create config symlink");
        assert_eq!(find_config(temp.path()), None);

        std::fs::write(&target, "").expect("write symlink target");
        assert_eq!(find_config(temp.path()), Some(link));
    }
}
