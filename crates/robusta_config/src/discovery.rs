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

/// Find the nearest `robusta.yaml` governing an input path, starting at the
/// path itself and walking through its ancestors.
///
/// `input_path` must already be absolute. Callers normalize their inputs
/// before any lookup so that every spelling of one path resolves to the same
/// ancestors, which is also what lets this walk be a plain
/// [`Path::ancestors`] traversal: `..` components are already gone.
pub fn discover_config_path(input_path: &Path) -> Option<PathBuf> {
    debug_assert!(input_path.is_absolute(), "discovery inputs are normalized before the walk");
    input_path.ancestors().find_map(find_config)
}

#[cfg(test)]
mod tests {
    use super::{discover_config_path, find_config};

    #[test]
    fn finds_nearest_ancestor_config() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let package = temp.path().join("src/main/java/example");
        std::fs::create_dir_all(&package).expect("create package directory");
        std::fs::write(temp.path().join("robusta.yaml"), "").expect("write root config");
        let nearest = temp.path().join("src/main/robusta.yaml");
        std::fs::write(&nearest, "").expect("write nearest config");

        let discovered = discover_config_path(&package.join("Example.java"));

        assert_eq!(discovered, Some(nearest));
    }

    #[test]
    fn starts_discovery_in_an_input_directory() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let package = temp.path().join("src/main/java/example");
        std::fs::create_dir_all(&package).expect("create package directory");
        let nearest = package.join("robusta.yaml");
        std::fs::write(&nearest, "").expect("write directory config");

        let discovered = discover_config_path(&package);

        assert_eq!(discovered, Some(nearest));
    }

    #[test]
    fn returns_none_when_no_ancestor_has_config() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let input = temp.path().join("src/Example.java");
        std::fs::create_dir_all(input.parent().expect("input has parent"))
            .expect("create input directory");

        assert_eq!(discover_config_path(&input), None);
    }

    #[test]
    fn a_directory_named_like_the_file_is_not_a_hit() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let package = temp.path().join("src");
        std::fs::create_dir_all(package.join("robusta.yaml")).expect("create decoy directory");
        let nearest = temp.path().join("robusta.yaml");
        std::fs::write(&nearest, "").expect("write root config");

        let discovered = discover_config_path(&package.join("Example.java"));

        assert_eq!(discovered, Some(nearest));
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
