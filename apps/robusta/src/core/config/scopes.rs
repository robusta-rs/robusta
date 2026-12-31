use std::path::Path;
use std::sync::Arc;

use robusta_formatter::Options;
use robusta_linter::{LintFilter, Linter, RunOptions};

use super::{ConfigLoader, LoadedSelection, editorconfig, main_config_path, nested::ConfigCache};
use crate::config_loader::LoadedConfig;
use crate::core::global_ignore::IgnoreMatcher;

/// The tools one command runs, and whether selection resolves their policies.
///
/// `format` resolves only formatter policy, `lint` only a linter, and `check`
/// both. Keeping that boundary here prevents one product tier from retaining
/// another tier's per-file state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionFeatures {
    format: bool,
    lint: bool,
    policies: bool,
}

impl SelectionFeatures {
    pub const FORMAT: Self = Self { format: true, lint: false, policies: true };
    pub const LINT: Self = Self { format: false, lint: true, policies: true };
    pub const CHECK: Self = Self { format: true, lint: true, policies: true };
    /// The files `check` selects without either policy, for `config --files`.
    pub const LIST: Self = Self { format: true, lint: true, policies: false };

    pub const fn resolves_format(self) -> bool {
        self.format && self.policies
    }

    pub const fn resolves_lint(self) -> bool {
        self.lint && self.policies
    }
}

/// What the requested tools do with one file, or neither tool's policy if a
/// configuration that governs the file is invalid.
#[derive(Default)]
pub struct SelectedPolicy {
    pub format_options: Option<Arc<Options>>,
    /// Shared by the files that resolve to the same configuration, so its
    /// dispatch buckets are built once.
    pub linter: Option<Arc<Linter>>,
}

/// Resolve configuration once per command while preserving per-file nested
/// discovery as the default mode.
pub struct ConfigScopes {
    loader: ConfigLoader,
    /// The main configuration's run-wide options, which apply to every file.
    run_options: RunOptions,
    /// The configuration nearest each file, unless one governs every file.
    nested: Option<ConfigCache<LoadedSelection>>,
    /// Governs the files `nested` finds no configuration for: the defaults, or
    /// without `nested` the main configuration or its error.
    fallback: Result<LoadedSelection, String>,
    /// EditorConfig files keyed by the nearest one, loaded once per path for
    /// commands that format.
    editorconfigs: Option<ConfigCache<editorconfig::Resolver>>,
}

impl ConfigScopes {
    /// Load the main configuration, which `explicit_config` gives or discovery
    /// upwards from `cwd`, an absolute directory, finds. Without `use_nested`
    /// it governs every file. EditorConfig discovery stays per file.
    ///
    /// # Errors
    ///
    /// Returns a message ready to print if the configuration fails to load.
    pub fn load(
        cwd: &Path,
        explicit_config: Option<&Path>,
        use_nested: bool,
        features: SelectionFeatures,
        filters: &[LintFilter],
    ) -> Result<Self, String> {
        let mut scopes = Self::new(use_nested, features, filters);
        if let Some(path) = main_config_path(cwd, explicit_config) {
            let main = scopes.loader.load(&path)?;
            scopes.run_options = main.run_options;
            match &mut scopes.nested {
                Some(cache) => cache.insert(path, Ok(main)),
                None => scopes.fallback = Ok(main),
            }
        }
        Ok(scopes)
    }

    /// The scopes of a `cwd` whose main configuration fails to load with
    /// `error`, which every file it governs returns.
    pub fn with_invalid_main(
        cwd: &Path,
        explicit_config: Option<&Path>,
        use_nested: bool,
        features: SelectionFeatures,
        error: String,
    ) -> Self {
        let mut scopes = Self::new(use_nested, features, &[]);
        match (&mut scopes.nested, main_config_path(cwd, explicit_config)) {
            (Some(cache), Some(path)) => cache.insert(path, Err(error)),
            _ => scopes.fallback = Err(error),
        }
        scopes
    }

    /// The scopes of a run without a main configuration.
    fn new(use_nested: bool, features: SelectionFeatures, filters: &[LintFilter]) -> Self {
        let loader = ConfigLoader { features, filters: filters.to_vec() };
        let fallback = loader
            .build(LoadedConfig::default(), Path::new(""))
            .expect("the defaults have no pattern to reject");
        Self {
            loader,
            run_options: RunOptions::default(),
            nested: use_nested.then(ConfigCache::default),
            fallback: Ok(fallback),
            editorconfigs: features.resolves_format().then(ConfigCache::default),
        }
    }

    /// Load the configuration that governs the files in `directory` before one of
    /// them is selected.
    ///
    /// # Errors
    ///
    /// See [`select`](Self::select).
    pub fn preload(&mut self, directory: &Path) -> Result<(), String> {
        let Self { loader, nested, fallback, .. } = self;
        loader.load_governing(nested, fallback, directory).map(drop)
    }

    /// The main configuration's run-wide options.
    pub fn run_options(&self) -> RunOptions {
        self.run_options
    }

    /// Resolve policy and file selection for one absolute input path.
    ///
    /// # Errors
    ///
    /// Returns a message ready to print if a configuration file governing
    /// `path` is invalid. Every file it governs returns the same message.
    pub fn select(&mut self, path: &Path) -> Result<Option<SelectedPolicy>, String> {
        self.select_for(path, self.loader.features)
    }

    /// [`select`](Self::select) for only `features` of those the scopes were loaded for.
    ///
    /// # Errors
    ///
    /// See [`select`](Self::select).
    pub fn select_for(
        &mut self,
        path: &Path,
        features: SelectionFeatures,
    ) -> Result<Option<SelectedPolicy>, String> {
        let Self { loader, nested, fallback, editorconfigs, .. } = self;
        let directory = path.parent().unwrap_or(path);
        let loaded = loader.load_governing(nested, fallback, directory)?;
        // A tool's list cannot re-include a path the shared list skips.
        let skips = |patterns: &IgnoreMatcher| patterns.is_ignored(path, false, true);
        if skips(&loaded.ignore_patterns) {
            return Ok(None);
        }
        let formats = features.format && !skips(&loaded.format_ignore_patterns);
        let lints = features.lint && !skips(&loaded.lint_ignore_patterns);
        if !formats && !lints {
            return Ok(None);
        }
        let format = loaded.format.as_mut().filter(|_| formats);
        let lint = loaded.lint.as_mut().filter(|_| lints);
        let editorconfig = match editorconfigs {
            Some(cache) if format.is_some() => cache.resolve_editorconfig(directory)?,
            _ => None,
        };
        let format_options =
            format.map(|format| format.resolve(editorconfig.as_deref(), path)).transpose()?;
        Ok(Some(SelectedPolicy {
            format_options,
            linter: lint.map(|lint| lint.apply_overrides(path)),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_features_materialize_only_requested_policy() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let source = temp.path().join("Example.java");
        std::fs::write(&source, "class Example {}\n").expect("write source");

        for (features, has_format_options, has_linter) in [
            (SelectionFeatures::FORMAT, true, false),
            (SelectionFeatures::LINT, false, true),
            (SelectionFeatures::CHECK, true, true),
            (SelectionFeatures::LIST, false, false),
        ] {
            let mut scopes = ConfigScopes::load(temp.path(), None, false, features, &[])
                .expect("build config scopes");
            let selected =
                scopes.select(&source).expect("resolve source").expect("source is selected");

            assert_eq!(selected.format_options.is_some(), has_format_options);
            assert_eq!(selected.linter.is_some(), has_linter);
        }
    }

    #[test]
    fn formatter_policy_is_shared_when_editorconfig_is_absent() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let first = temp.path().join("First.java");
        let second = temp.path().join("Second.java");
        std::fs::write(&first, "class First {}\n").expect("write first source");
        std::fs::write(&second, "class Second {}\n").expect("write second source");

        let mut scopes =
            ConfigScopes::load(temp.path(), None, false, SelectionFeatures::FORMAT, &[])
                .expect("build config scopes");
        let first =
            scopes.select(&first).expect("resolve first source").expect("first source is selected");
        let second = scopes
            .select(&second)
            .expect("resolve second source")
            .expect("second source is selected");

        assert!(Arc::ptr_eq(
            first.format_options.as_ref().expect("format policy requested"),
            second.format_options.as_ref().expect("format policy requested"),
        ));
    }

    #[test]
    fn formatter_policy_is_shared_when_editorconfig_has_no_java_override() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let first = temp.path().join("First.java");
        let second = temp.path().join("Second.java");
        std::fs::write(&first, "class First {}\n").expect("write first source");
        std::fs::write(&second, "class Second {}\n").expect("write second source");
        std::fs::write(
            temp.path().join(".editorconfig"),
            "[*]\nindent_size = 2\n[*.md]\nindent_size = 8\n",
        )
        .expect("write editorconfig");

        let mut scopes =
            ConfigScopes::load(temp.path(), None, false, SelectionFeatures::FORMAT, &[])
                .expect("build config scopes");
        let first =
            scopes.select(&first).expect("resolve first source").expect("first source is selected");
        let second = scopes
            .select(&second)
            .expect("resolve second source")
            .expect("second source is selected");
        let first = first.format_options.as_ref().expect("format policy requested");
        let second = second.format_options.as_ref().expect("format policy requested");

        assert_eq!(first.indent_width.value(), 2);
        assert!(Arc::ptr_eq(first, second));
    }

    #[test]
    fn formatter_policy_is_owned_for_a_real_editorconfig_override() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let ordinary = temp.path().join("Ordinary.java");
        let generated = temp.path().join("generated/Generated.java");
        std::fs::create_dir_all(generated.parent().expect("generated source has parent"))
            .expect("create generated directory");
        std::fs::write(&ordinary, "class Ordinary {}\n").expect("write ordinary source");
        std::fs::write(&generated, "class Generated {}\n").expect("write generated source");
        std::fs::write(
            temp.path().join(".editorconfig"),
            "[*]\nindent_size = 2\n[generated/*.java]\nindent_size = 8\n",
        )
        .expect("write editorconfig");

        let mut scopes =
            ConfigScopes::load(temp.path(), None, false, SelectionFeatures::FORMAT, &[])
                .expect("build config scopes");
        let ordinary = scopes
            .select(&ordinary)
            .expect("resolve ordinary source")
            .expect("ordinary source is selected")
            .format_options
            .expect("format policy requested");
        let generated = scopes
            .select(&generated)
            .expect("resolve generated source")
            .expect("generated source is selected")
            .format_options
            .expect("format policy requested");

        assert_eq!(ordinary.indent_width.value(), 2);
        assert_eq!(generated.indent_width.value(), 8);
        assert!(!Arc::ptr_eq(&ordinary, &generated));
    }

    #[test]
    fn editorconfig_cache_reuses_parsed_files_and_shared_formatter_policies() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let config = temp.path().join(".editorconfig");
        let first = temp.path().join("First.java");
        let sibling = temp.path().join("nested/Sibling.java");
        std::fs::create_dir_all(sibling.parent().unwrap()).unwrap();
        std::fs::write(&config, "[*]\nindent_size = 2\n").unwrap();
        let mut scopes =
            ConfigScopes::load(temp.path(), None, false, SelectionFeatures::FORMAT, &[]).unwrap();

        let first = scopes.select(&first).unwrap().unwrap().format_options.unwrap();
        std::fs::write(&config, "[*]\nindent_size = 8\n").unwrap();
        let sibling = scopes.select(&sibling).unwrap().unwrap().format_options.unwrap();

        assert_eq!(sibling.indent_width.value(), 2);
        assert!(Arc::ptr_eq(&first, &sibling));
    }

    #[test]
    fn editorconfig_cache_reads_a_shared_parent_file_once() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let parent = temp.path().join(".editorconfig");
        for directory in ["a", "b"] {
            std::fs::create_dir_all(temp.path().join(directory)).unwrap();
            std::fs::write(
                temp.path().join(directory).join(".editorconfig"),
                "[*.java]\nmax_line_length = 90\n",
            )
            .unwrap();
        }
        std::fs::write(&parent, "root = true\n[*]\nindent_size = 4\n").unwrap();
        let mut scopes =
            ConfigScopes::load(temp.path(), None, false, SelectionFeatures::FORMAT, &[]).unwrap();

        let first = temp.path().join("a/First.java");
        let first = scopes.select(&first).unwrap().unwrap().format_options.unwrap();
        std::fs::write(&parent, "root = true\n[*]\nindent_size = 8\n").unwrap();
        let second = temp.path().join("b/Second.java");
        let second = scopes.select(&second).unwrap().unwrap().format_options.unwrap();

        assert_eq!((first.indent_width.value(), first.line_width.value()), (4, 90));
        assert_eq!((second.indent_width.value(), second.line_width.value()), (4, 90));
    }

    #[test]
    fn editorconfig_cache_retains_a_failed_read() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let config = temp.path().join(".editorconfig");
        std::fs::write(&config, [0xff]).unwrap();
        let mut scopes =
            ConfigScopes::load(temp.path(), None, false, SelectionFeatures::FORMAT, &[]).unwrap();

        let first = scopes.select(&temp.path().join("First.java")).err().unwrap();
        assert!(first.contains(".editorconfig: failed to read .editorconfig: "), "{first}");
        std::fs::write(&config, "[*]\nindent_size = 2\n").unwrap();
        assert_eq!(scopes.select(&temp.path().join("Sibling.java")).err(), Some(first));
    }

    #[test]
    fn per_file_resolution_preserves_the_nearest_scope_after_an_outer_cache_candidate() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let outer = temp.path().join("project/src/Outer.java");
        let nested = temp.path().join("project/src/nested/Nested.java");
        std::fs::create_dir_all(outer.parent().expect("outer source has parent"))
            .expect("create outer source directory");
        std::fs::create_dir_all(nested.parent().expect("nested source has parent"))
            .expect("create nested source directory");
        std::fs::write(&outer, "class Outer {}\n").expect("write outer source");
        std::fs::write(&nested, "class Nested {}\n").expect("write nested source");
        std::fs::write(temp.path().join("project/robusta.yaml"), "format:\n  line-width: 90\n")
            .expect("write outer config");
        std::fs::write(
            temp.path().join("project/src/nested/robusta.yaml"),
            "format:\n  line-width: 120\n",
        )
        .expect("write nested config");

        let mut scopes =
            ConfigScopes::load(temp.path(), None, true, SelectionFeatures::FORMAT, &[])
                .expect("build config scopes");

        let outer_policy =
            scopes.select(&outer).expect("resolve outer source").expect("outer source is selected");
        let nested_policy = scopes
            .select(&nested)
            .expect("resolve nested source")
            .expect("nested source is selected");
        let outer_options = outer_policy.format_options.expect("format policy requested");
        let nested_options = nested_policy.format_options.expect("format policy requested");

        assert_eq!(outer_options.line_width.value(), 90);
        assert_eq!(nested_options.line_width.value(), 120);
    }
}
