// Directory adapted from https://github.com/oxc-project/oxc/tree/0e6498f7e218420153910074d5a55bbef7c1c1d4/apps/oxfmt/src/core/config

pub mod editorconfig;
mod nested;
mod overrides;
mod scopes;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use robusta_config::IgnorePatterns;
use robusta_formatter::Options;
use robusta_linter::{LintFilter, RunOptions};
use rustc_hash::FxHashMap;

pub use self::overrides::FormatOverrides;
pub use self::scopes::{ConfigScopes, SelectedPolicy, SelectionFeatures};

use self::editorconfig::{Resolver, apply_editorconfig};
use self::nested::ConfigCache;
use super::format_config::FormatConfig;
use super::global_ignore::IgnoreMatcher;
use super::options::{to_robusta_formatter, validate};
use crate::config_loader::{self, Config, LoadedConfig};
use crate::utils::normalize_path;

/// What one configuration sets for the files it governs: the requested command
/// policy plus the compiled ignore pattern lists, rooted at its directory.
struct LoadedSelection {
    format: Option<FormatPolicy>,
    lint: Option<robusta_linter::Config>,
    run_options: RunOptions,
    run_option: Option<&'static str>,
    /// Compiled once per config, like the run's command-line patterns, and
    /// consulted per selected file rather than during the walk: this scope's
    /// own nested configs are only discovered as their files are reached.
    ignore_patterns: IgnoreMatcher,
    format_ignore_patterns: IgnoreMatcher,
    lint_ignore_patterns: IgnoreMatcher,
}

/// Everything a configuration load needs besides the file itself, shared by the
/// main configuration, nested ones and the defaults.
struct ConfigLoader {
    features: SelectionFeatures,
    /// The run's ordered CLI severity filters.
    filters: Vec<LintFilter>,
}

impl ConfigLoader {
    fn load(&self, path: &Path) -> Result<LoadedSelection, String> {
        let root = path.parent().unwrap_or_else(|| Path::new(""));
        self.build(config_loader::load_path(path)?, root)
            .map_err(|err| format!("{}: {err}", path.display()))
    }

    fn load_nested(&self, path: &Path) -> Result<LoadedSelection, String> {
        let loaded = self.load(path)?;
        if let Some(option) = loaded.run_option {
            return Err(format!(
                "{}: {option} is only supported in the main configuration; move the option to the main configuration",
                path.display()
            ));
        }
        Ok(loaded)
    }

    /// The configuration that governs the files in `directory`: the one at or nearest above it,
    /// or `fallback`.
    fn load_governing<'c>(
        &self,
        nested: &'c mut Option<ConfigCache<LoadedSelection>>,
        fallback: &'c mut Result<LoadedSelection, String>,
        directory: &Path,
    ) -> Result<&'c mut LoadedSelection, String> {
        if let Some(cache) = nested
            && let Some(nearest) =
                cache.resolve(directory, robusta_config::find_config, |_, path| {
                    self.load_nested(path)
                })?
        {
            return Ok(nearest);
        }
        fallback.as_mut().map_err(|error| error.clone())
    }

    /// Build the policies of a configuration in the directory `root`.
    fn build(&self, loaded: LoadedConfig, root: &Path) -> io::Result<LoadedSelection> {
        let LoadedConfig { config, format, run_option } = loaded;
        let compile =
            |patterns: &IgnorePatterns| IgnoreMatcher::new(&[], patterns.as_slice(), root);
        Ok(LoadedSelection {
            ignore_patterns: compile(&config.ignore_patterns)?,
            format_ignore_patterns: compile(&config.format_ignore_patterns)?,
            lint_ignore_patterns: compile(&config.lint_ignore_patterns)?,
            run_options: config.lint.options(),
            run_option,
            format: self.features.resolves_format().then(|| {
                let overrides = FormatOverrides::new(config.format_overrides, root);
                FormatPolicy::new(format, config.options, overrides)
            }),
            lint: self
                .features
                .resolves_lint()
                .then(|| config.lint.with_filters(&self.filters).build(root)),
        })
    }
}

/// Formatter options for the files one `robusta.yaml` governs.
///
/// Matching `format.overrides` replace settings, then `.editorconfig` fills
/// the fields left unset.
pub struct FormatPolicy {
    /// The format section as written, before `.editorconfig` fills it.
    config: FormatConfig,
    /// `config` translated on its own, for files without an `.editorconfig`.
    options: Arc<Options>,
    overrides: FormatOverrides,
    /// Shared root policies keyed by the nearest EditorConfig path.
    roots: FxHashMap<PathBuf, Arc<Options>>,
}

impl FormatPolicy {
    /// `options` is `config` passed through the gate, as loading does.
    pub fn new(config: FormatConfig, options: Options, overrides: FormatOverrides) -> Self {
        Self { config, options: Arc::new(options), overrides, roots: FxHashMap::default() }
    }

    /// Resolve the options for `path`.
    ///
    /// Fast path: a file no override or per-file `.editorconfig` section
    /// changes shares the translation of its `.editorconfig` files' `[*]` sections.
    ///
    /// # Errors
    ///
    /// Returns an error if `.editorconfig` supplies a width outside its option's range.
    pub fn resolve(
        &mut self,
        editorconfig: Option<&Resolver>,
        path: &Path,
    ) -> Result<Arc<Options>, String> {
        let overrides = self.overrides.matching(path);
        let editorconfig_overrides =
            editorconfig.and_then(|resolver| resolver.resolve_overrides(path));
        let shared = overrides.is_empty() && editorconfig_overrides.is_none();
        if shared {
            let Some(resolver) = editorconfig else {
                return Ok(Arc::clone(&self.options));
            };
            if let Some(root) = self.roots.get(resolver.path()) {
                return Ok(Arc::clone(root));
            }
        }

        let mut config = self.config.clone();
        for format in overrides {
            config.merge(format);
        }
        if let Some(resolver) = editorconfig {
            let properties =
                editorconfig_overrides.as_ref().unwrap_or_else(|| resolver.root_properties());
            apply_editorconfig(&mut config, properties).map_err(|err| {
                format!("{}: {err}", resolver.origin(path, err.property).display())
            })?;
        }
        let validated = validate(&config).expect(
            "robusta.yaml and its overrides passed the gate and .editorconfig fills only in-range values",
        );
        let resolved = Arc::new(to_robusta_formatter(&config, validated));
        if shared && let Some(resolver) = editorconfig {
            self.roots.insert(resolver.path().to_path_buf(), Arc::clone(&resolved));
        }
        Ok(resolved)
    }
}

/// The configuration that applies to `cwd`: `explicit_config` relative to it,
/// otherwise the nearest `robusta.yaml` at or above it.
fn main_config_path(cwd: &Path, explicit_config: Option<&Path>) -> Option<PathBuf> {
    match explicit_config {
        Some(config_path) => Some(normalize_path(cwd.join(config_path))),
        None => cwd.ancestors().find_map(robusta_config::find_config),
    }
}

/// Load the configuration that applies to `cwd`, an absolute directory, or the
/// defaults without one.
///
/// # Errors
///
/// Returns a message ready to print if the configuration file is invalid.
pub fn load_main_config(
    cwd: &Path,
    explicit_config: Option<&Path>,
) -> Result<LoadedConfig, String> {
    match main_config_path(cwd, explicit_config) {
        Some(path) => config_loader::load_path(&path),
        None => Ok(LoadedConfig::default()),
    }
}

/// Resolve the configuration that applies to `cwd` as [`load_main_config`] does,
/// with the settings it leaves unset filled from `.editorconfig`.
///
/// # Errors
///
/// Returns a message ready to print if a configuration file is invalid.
pub fn resolve_config(cwd: &Path, explicit_config: Option<&Path>) -> Result<Config, String> {
    let LoadedConfig { mut config, format, .. } = load_main_config(cwd, explicit_config)?;
    let mut editorconfigs = ConfigCache::default();
    let editorconfig = editorconfigs.resolve_editorconfig(cwd)?;
    let mut policy = FormatPolicy::new(format, config.options, FormatOverrides::default());
    config.options = Arc::unwrap_or_clone(policy.resolve(editorconfig.as_deref(), cwd)?);
    Ok(config)
}
