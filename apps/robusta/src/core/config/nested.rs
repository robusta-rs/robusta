use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;

use super::editorconfig;

pub struct ConfigCache<T> {
    /// Parsed files and failed loads, so each file is read once.
    configs: FxHashMap<PathBuf, Result<T, String>>,
    /// Confirmed nearest scopes and misses, shared by sibling files.
    scopes: FxHashMap<PathBuf, Option<PathBuf>>,
}

impl<T> Default for ConfigCache<T> {
    fn default() -> Self {
        Self { configs: FxHashMap::default(), scopes: FxHashMap::default() }
    }
}

impl<T> ConfigCache<T> {
    pub fn insert(&mut self, path: PathBuf, config: Result<T, String>) {
        self.configs.insert(path, config);
    }

    /// The config at or nearest above `directory`, loaded on first use. `find`
    /// looks for it directly inside one directory. `load` receives the cache, so
    /// a config can build on the cached configs above it.
    pub fn resolve(
        &mut self,
        directory: &Path,
        find: fn(&Path) -> Option<PathBuf>,
        load: impl FnOnce(&mut Self, &Path) -> Result<T, String>,
    ) -> Result<Option<&mut T>, String> {
        let Some(config_path) = nearest_config_path(directory, find, &mut self.scopes) else {
            return Ok(None);
        };
        if !self.configs.contains_key(&config_path) {
            let loaded = load(self, &config_path);
            self.configs.insert(config_path.clone(), loaded);
        }
        match self.configs.get_mut(&config_path).expect("the config was loaded above") {
            Ok(config) => Ok(Some(config)),
            Err(message) => Err(message.clone()),
        }
    }
}

impl ConfigCache<editorconfig::Resolver> {
    /// The `.editorconfig` files for `directory`. A file's resolver builds on
    /// the cached resolver of the files above it, so each file is read once.
    pub fn resolve_editorconfig(
        &mut self,
        directory: &Path,
    ) -> Result<Option<&mut editorconfig::Resolver>, String> {
        self.resolve(directory, editorconfig::find_editorconfig, Self::load_editorconfig)
    }

    fn load_editorconfig(&mut self, path: &Path) -> Result<editorconfig::Resolver, String> {
        let file = editorconfig::ConfigFile::load(path)?;
        let parent = match path.parent().and_then(Path::parent) {
            Some(directory) if !file.is_root() => self.resolve_editorconfig(directory)?,
            _ => None,
        };
        Ok(editorconfig::Resolver::new(file, parent.as_deref()))
    }
}

/// Resolve the config nearest a selected file's directory through the walk-wide
/// directory cache. Every probed directory receives the final scope, including
/// `None`, so sibling files stop at the first previously resolved ancestor.
/// Directories below an outer cached scope are still probed before that cache
/// hit, which is what lets a closer nested config win.
fn nearest_config_path(
    directory: &Path,
    find: fn(&Path) -> Option<PathBuf>,
    scopes: &mut FxHashMap<PathBuf, Option<PathBuf>>,
) -> Option<PathBuf> {
    // On Windows, `file:///` names no drive, so the language server has an empty path for it.
    debug_assert!(
        directory.is_absolute() || directory.as_os_str().is_empty(),
        "selected paths are normalized before config discovery"
    );
    let mut probed = Vec::new();
    let mut resolved = None;
    for directory in directory.ancestors() {
        if let Some(cached) = scopes.get(directory) {
            resolved.clone_from(cached);
            break;
        }

        probed.push(directory.to_path_buf());
        resolved = find(directory);
        if resolved.is_some() {
            break;
        }
    }

    for directory in probed {
        scopes.insert(directory, resolved.clone());
    }
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_config_discovery_reuses_a_confirmed_parent_scope() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let config = temp.path().join("project/robusta.yaml");
        let first = temp.path().join("project/src/main/java/First.java");
        let sibling = temp.path().join("project/src/main/java/Sibling.java");
        std::fs::create_dir_all(first.parent().expect("source has parent"))
            .expect("create source directory");
        std::fs::write(&config, "").expect("write config");

        let mut scopes = FxHashMap::default();
        assert_eq!(
            nearest_config_path(
                first.parent().expect("source has parent"),
                robusta_config::find_config,
                &mut scopes
            ),
            Some(config.clone())
        );
        std::fs::remove_file(&config).expect("remove config after its scope is confirmed");

        assert_eq!(
            nearest_config_path(
                sibling.parent().expect("source has parent"),
                robusta_config::find_config,
                &mut scopes
            ),
            Some(config)
        );
    }
}
