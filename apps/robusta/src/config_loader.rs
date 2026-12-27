use std::path::Path;

use robusta_config::IgnorePatterns;
use robusta_formatter::Options;
use robusta_linter::{ConfigStoreBuilder, OptionsConfig};

use crate::config_file::{ConfigFile, FormatOverrideConfig, FormatSection};
use crate::core::format_config::FormatConfig;
use crate::core::options::{to_robusta_formatter, validate};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Config {
    pub options: Options,
    pub ignore_patterns: IgnorePatterns,
    pub format_ignore_patterns: IgnorePatterns,
    pub lint_ignore_patterns: IgnorePatterns,
    pub format_overrides: Vec<FormatOverrideConfig>,
    pub lint: ConfigStoreBuilder,
}

#[derive(Debug, Default)]
pub struct LoadedConfig {
    pub config: Config,
    /// The format section as written, for `.editorconfig` to fill.
    pub(crate) format: FormatConfig,
    /// The first run-wide option the file sets, even to its default.
    pub(crate) run_option: Option<&'static str>,
}

fn into_config(config: ConfigFile) -> Result<Config, String> {
    // Destructure exhaustively so a new schema field cannot be added without
    // forcing this projection to consume it.
    let ConfigFile { format, ignore_patterns, lint } = config;

    let FormatSection {
        format_config: format,
        overrides: format_overrides,
        ignore_patterns: format_ignore_patterns,
    } = format.unwrap_or_default();
    let options = to_robusta_formatter(&format, validate(&format)?);
    let format_overrides = format_overrides.unwrap_or_default();
    for r#override in &format_overrides {
        validate(&r#override.options)?;
    }
    let mut lint = lint.unwrap_or_default();
    let lint_ignore_patterns = lint.ignore_patterns.take();

    Ok(Config {
        options,
        ignore_patterns: ignore_patterns.unwrap_or_default(),
        format_ignore_patterns: format_ignore_patterns.unwrap_or_default(),
        lint_ignore_patterns: lint_ignore_patterns.unwrap_or_default(),
        format_overrides,
        lint: ConfigStoreBuilder::from_config(lint)
            .map_err(|err| format!("invalid lint config: {err}"))?,
    })
}

/// # Errors
///
/// Returns an error when the YAML is malformed or an option value is invalid.
#[cfg(test)]
pub fn parse_config(source: &str) -> Result<Config, String> {
    into_config(parse_config_file(source)?)
}

fn parse_config_file(source: &str) -> Result<ConfigFile, String> {
    Ok(serde_saphyr::from_str_with_options::<Option<ConfigFile>>(
        source,
        serde_saphyr::options! {
            strict_booleans: true,
            lowercase_radix_prefixes_only: true,
            merge_keys: serde_saphyr::MergeKeyPolicy::AsOrdinary,
            ignore_binary_tag_for_string: true,
        },
    )
    .map_err(|err| format!("failed to parse config: {err}"))?
    .unwrap_or_default())
}

fn load_config(source: &str) -> Result<LoadedConfig, String> {
    let config = parse_config_file(source)?;
    let format = config.format.as_ref().map_or_default(|format| format.format_config.clone());
    let run_option = config.lint.as_ref().and_then(|lint| first_run_option(&lint.options));
    let config = into_config(config)?;
    Ok(LoadedConfig { config, format, run_option })
}

fn first_run_option(options: &OptionsConfig) -> Option<&'static str> {
    let OptionsConfig { deny_warnings, max_warnings, report_unused_suppressions } = options;
    [
        ("lint.options.deny-warnings", deny_warnings.is_some()),
        ("lint.options.max-warnings", max_warnings.is_some()),
        ("lint.options.report-unused-suppressions", report_unused_suppressions.is_some()),
    ]
    .into_iter()
    .find_map(|(name, set)| set.then_some(name))
}

/// # Errors
///
/// Returns an error that names `path` when the file cannot be read, its YAML
/// is malformed, or an option value is invalid.
pub fn load_path(path: &Path) -> Result<LoadedConfig, String> {
    std::fs::read_to_string(path)
        .map_err(|err| format!("failed to read config: {err}"))
        .and_then(|source| load_config(&source))
        .map_err(|message| format!("{}: {message}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{load_config, load_path, parse_config};
    use crate::mode::to_yaml;
    use robusta_config::{IgnorePatterns, discover_config_path};
    use robusta_diagnostics::Severity;
    use robusta_linter::RunOptions;

    #[test]
    fn resolved_yaml_round_trips_the_typed_config() {
        let config = parse_config(
            r#"
format:
  line-width: 88
  indent-style: tab
  indent-width: 2
  after-closing-brace: new-line
  import-order:
    sections: [static, type, module]
    groups:
      - ["org", "com"]
  text-blocks: true
  insert-final-newline: false
ignore-patterns: ["generated/", "!generated/Keep.java"]
lint:
  rules:
    modifier-order: warn
    uppercase-long-suffix: deny
"#,
        )
        .expect("source config should parse");

        let yaml = to_yaml(&config).expect("resolved config should serialize");
        let reparsed = parse_config(&yaml).expect("printed config should be valid robusta.yaml");

        assert_eq!(reparsed, config);
        assert!(yaml.contains("line-width: 88"));
        assert!(yaml.contains("indent-style: tab"));
        assert!(yaml.contains("after-closing-brace: new-line"));
        assert!(yaml.contains("javadoc: false"));
        assert!(yaml.contains("text-blocks: true"));
        assert!(yaml.contains("line-ending: lf"));
        assert!(yaml.contains("insert-final-newline: false"));
        assert!(yaml.contains("redundant-return: allow"));
    }

    #[test]
    fn javadoc_settings_round_trip_through_config_show() {
        let config = parse_config(
            "format:\n  javadoc:\n    line-wrapping-style: keep\n    description-with-dot: summary\n",
        )
        .expect("javadoc settings should parse");
        let yaml = to_yaml(&config).expect("resolved config should serialize");

        assert!(yaml.contains("line-wrapping-style: keep"), "{yaml}");
        assert!(yaml.contains("description-with-dot: summary"), "{yaml}");
        assert!(yaml.contains("comment-line-strategy: single-line"), "{yaml}");
        assert_eq!(parse_config(&yaml).expect("printed config should parse"), config);
    }

    #[test]
    fn unused_suppression_config_accepts_only_canonical_severities() {
        let omitted = parse_config("").expect("empty config should parse");
        assert_eq!(omitted.lint.options().report_unused_suppressions, None);
        for (value, expected) in
            [("allow", None), ("warn", Some(Severity::Warning)), ("deny", Some(Severity::Error))]
        {
            let config = parse_config(&format!(
                "lint:\n  options:\n    report-unused-suppressions: {value}\n"
            ))
            .expect("severity should parse");
            assert_eq!(config.lint.options().report_unused_suppressions, expected);
            let yaml = to_yaml(&config).expect("serialize config");
            assert!(yaml.contains(&format!("report-unused-suppressions: {value}\n")));
            let reparsed = parse_config(&yaml).expect("round trip");
            assert_eq!(reparsed.lint.options(), config.lint.options());
        }
        for value in ["true", "false", "off", "error", "0", "1", "2", "info", "[]", "{}"] {
            let config = format!("lint:\n  options:\n    report-unused-suppressions: {value}\n");
            assert!(parse_config(&config).is_err(), "{config}");
            let config = format!("lint:\n  rules:\n    unused-import: {value}\n");
            assert!(parse_config(&config).is_err(), "{config}");
        }
        assert!(parse_config("lint:\n  report-unused-suppressions: true\n").is_err());
    }

    #[test]
    fn warning_limits_accept_a_boolean_and_a_non_negative_integer() {
        let omitted = parse_config("").expect("empty config should parse");
        assert!(!omitted.lint.options().deny_warnings);
        assert_eq!(omitted.lint.options().max_warnings, None);
        for (option, check) in [
            ("deny-warnings: true", RunOptions { deny_warnings: true, ..RunOptions::default() }),
            ("deny-warnings: false", RunOptions::default()),
            ("max-warnings: 0", RunOptions { max_warnings: Some(0), ..RunOptions::default() }),
            ("max-warnings: 10", RunOptions { max_warnings: Some(10), ..RunOptions::default() }),
        ] {
            let config = parse_config(&format!("lint:\n  options:\n    {option}\n"))
                .expect("option should parse");
            assert_eq!(config.lint.options(), check, "{option}");
            let yaml = to_yaml(&config).expect("serialize config");
            let reparsed = parse_config(&yaml).expect("round trip");
            assert_eq!(reparsed.lint.options(), check, "{yaml}");
        }
        for value in ["1", "\"true\"", "yes", "warn", "[]", "{}"] {
            let config = format!("lint:\n  options:\n    deny-warnings: {value}\n");
            assert!(parse_config(&config).is_err(), "{config}");
        }
        for value in ["-1", "1.5", "\"10\"", "0X10", "true", "[]", "{}"] {
            let config = format!("lint:\n  options:\n    max-warnings: {value}\n");
            assert!(parse_config(&config).is_err(), "{config}");
        }
    }

    #[test]
    fn a_scalar_of_another_type_is_named_in_the_error() {
        let error =
            parse_config("format:\n  text-blocks: google\n").expect_err("a string should fail");

        assert!(error.contains("invalid type: string \"google\""), "{error}");
    }

    #[test]
    fn a_merge_key_is_an_unknown_key() {
        let error = parse_config("<<: { format: { line-width: 120 } }\n")
            .expect_err("a merge key should fail");

        assert!(error.contains("unknown field `<<`"), "{error}");
    }

    #[test]
    fn a_loaded_config_names_its_first_run_wide_option() {
        for (source, expected) in [
            ("", None),
            ("lint:\n  options: {}\n", None),
            ("lint:\n  options:\n    deny-warnings: null\n", None),
            ("lint:\n  options:\n    max-warnings: ~\n", None),
            ("lint:\n  options:\n    report-unused-suppressions:\n", None),
            ("lint:\n  options:\n    deny-warnings: false\n", Some("lint.options.deny-warnings")),
            ("lint:\n  options:\n    max-warnings: 3\n", Some("lint.options.max-warnings")),
            (
                "lint:\n  options:\n    report-unused-suppressions: allow\n",
                Some("lint.options.report-unused-suppressions"),
            ),
            (
                "lint:\n  options:\n    report-unused-suppressions: warn\n    max-warnings: 3\n",
                Some("lint.options.max-warnings"),
            ),
            (
                "lint:\n  options:\n    deny-warnings: null\n    max-warnings: 0\n",
                Some("lint.options.max-warnings"),
            ),
        ] {
            let loaded = load_config(source).expect("config should load");
            assert_eq!(loaded.run_option, expected, "{source}");
        }
    }

    #[test]
    fn overrides_round_trip_through_config_show() {
        let config = parse_config(
            r#"
format:
  overrides:
    - files: ["**/src/test/**", "./Top.java"]
      options:
        javadoc:
          capitalize-descriptions: true
    - files: ["generated/**"]
      exclude-files: ["generated/Keep.java"]
      options:
        import-order:
          sections: [static]
lint:
  overrides:
    - files: ["./Top.java"]
      rules:
        unused-local-variable: [deny, { ignore-pattern: "^spare" }]
"#,
        )
        .expect("config should parse");
        let yaml = to_yaml(&config).expect("serialize config");

        assert!(yaml.contains("- ./Top.java\n"), "{yaml}");
        assert_eq!(parse_config(&yaml).expect("printed config should parse"), config);
    }

    #[test]
    fn parse_config_reads_ignore_patterns() {
        let config = parse_config(
            r#"
ignore-patterns:
  - "generated/"
  - "!generated/Keep.java"
format:
  indent-width: 2
  ignore-patterns: ["vendored/"]
lint:
  ignore-patterns: ["legacy/"]
"#,
        )
        .expect("config should parse");

        assert_eq!(config.options.indent_width.value(), 2);
        assert_eq!(
            config.ignore_patterns,
            IgnorePatterns::new(["generated/", "!generated/Keep.java"])
        );
        assert_eq!(config.format_ignore_patterns, IgnorePatterns::new(["vendored/"]));
        assert_eq!(config.lint_ignore_patterns, IgnorePatterns::new(["legacy/"]));
    }

    #[test]
    fn parse_config_defaults_to_no_ignore_patterns() {
        let config = parse_config("format:\n  indent-width: 2\n  ignore-patterns:\nlint: {}\n")
            .expect("config should parse");

        assert_eq!(config.ignore_patterns, IgnorePatterns::default());
        assert_eq!(config.format_ignore_patterns, IgnorePatterns::default());
        assert_eq!(config.lint_ignore_patterns, IgnorePatterns::default());
    }

    #[test]
    fn parse_config_rejects_invalid_ignore_patterns() {
        for (pattern, reason) in
            [("../x", "`..` is not supported"), ("*.[java", "must end with `]`")]
        {
            for (section, indent, line) in
                [("", "", 1), ("format:\n", "  ", 2), ("lint:\n", "  ", 2)]
            {
                let error =
                    parse_config(&format!("{section}{indent}ignore-patterns: [{pattern:?}]\n"))
                        .expect_err("invalid pattern should fail the config");

                assert!(error.contains(&format!("{pattern:?}")), "{error}");
                assert!(error.contains(reason), "{error}");
                assert!(error.contains(&format!("line {line} column")), "{error}");
            }
        }
    }

    #[test]
    fn discovered_config_loads_its_options_and_ignore_patterns() {
        let temp = tempfile::tempdir().expect("create temp directory");
        let input_dir = temp.path().join("src");
        std::fs::create_dir_all(&input_dir).expect("failed to create input dir");
        let config_path = temp.path().join("robusta.yaml");
        std::fs::write(
            &config_path,
            r#"
format:
  line-width: 88
  indent-width: 2
ignore-patterns: ["generated/"]
"#,
        )
        .expect("failed to write config");

        let discovered = discover_config_path(&input_dir.join("Example.java"))
            .expect("config should be discovered");
        let loaded = load_path(&discovered).expect("loading should not fail");

        assert_eq!(discovered, config_path);
        assert_eq!(loaded.config.options.line_width.value(), 88);
        assert_eq!(loaded.config.options.indent_width.value(), 2);
        assert_eq!(loaded.config.ignore_patterns, IgnorePatterns::new(["generated/"]));
    }
}
