use std::{fmt, path::Path};

use robusta_diagnostics::Severity;

use crate::{
    LintFilter, RuleCategory, RuleConfiguration, RuleSeverityConfig,
    rules::{RULES, RuleEnum},
};

use super::{
    Config, LintConfigFile, LintOverride, LintRules, OptionsConfig, RuleConfig, RunOptions,
    config_store::{ResolvedOverride, rule_entry},
};

/// The rules and run-wide options one configuration sets, before
/// command-line filters and overrides.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigStoreBuilder {
    /// Each enabled rule and each `allow` rule with settings, in registry
    /// order, with whether it runs.
    rules: Vec<(RuleConfiguration, bool)>,
    /// The rule values of each `overrides` entry, in configuration order.
    overrides: Vec<ResolvedOverride>,
    options: RunOptions,
}

impl Default for ConfigStoreBuilder {
    fn default() -> Self {
        Self {
            rules: RULES
                .iter()
                .filter_map(|rule| {
                    default_category_severity(rule.category())
                        .severity()
                        .map(|severity| (RuleConfiguration::new(rule.clone(), severity), true))
                })
                .collect(),
            overrides: Vec::new(),
            options: RunOptions::default(),
        }
    }
}

impl ConfigStoreBuilder {
    /// # Errors
    ///
    /// Returns [`ConfigBuilderError`] for an unknown category or rule, or an
    /// invalid rule value.
    pub fn from_config(config: LintConfigFile) -> Result<Self, ConfigBuilderError> {
        // File selection reads `ignore-patterns` before any linter is built.
        let LintConfigFile {
            categories,
            rules: mut rule_configs,
            overrides,
            options,
            ignore_patterns: _,
        } = config;
        for category in categories.keys() {
            if RuleCategory::from_name(category).is_none() {
                return Err(ConfigBuilderError::UnknownCategory(category.clone()));
            }
        }
        let mut rules = Vec::new();
        for rule in RULES.iter() {
            let config = rule_configs.remove(rule.name()).unwrap_or_else(|| {
                let category = rule.category();
                RuleConfig::Severity(
                    categories
                        .get(category.as_str())
                        .copied()
                        .unwrap_or_else(|| default_category_severity(category)),
                )
            });
            let (configured, enabled) = configure_rule(rule, config)?;
            // An `allow` rule without settings is the same as one left out.
            if enabled || configured.rule().to_configuration().is_some() {
                rules.push((configured, enabled));
            }
        }
        reject_unknown_rules(&rule_configs)?;
        let overrides = overrides
            .unwrap_or_default()
            .into_iter()
            .map(resolve_override)
            .collect::<Result<_, _>>()?;
        Ok(Self { rules, overrides, options: options.into() })
    }

    pub fn options(&self) -> RunOptions {
        self.options
    }

    /// Apply each filter in order to the result of the previous one.
    #[must_use]
    pub fn with_filters(mut self, filters: &[LintFilter]) -> Self {
        if filters.is_empty() {
            return self;
        }
        let mut entries =
            RULES.iter().map(|rule| rule_entry(&self.rules, rule).cloned()).collect::<Vec<_>>();

        for filter in filters {
            let severity = filter.severity().severity();
            for (rule, entry) in RULES.iter().zip(&mut entries) {
                if filter.kind().matches(rule) {
                    let configured = entry.take();
                    *entry = severity.map(|severity| {
                        let configured = configured.map_or_else(
                            || RuleConfiguration::new(rule.clone(), severity),
                            |(configured, _)| configured.with_severity(severity),
                        );
                        (configured, true)
                    });
                }
            }
        }

        self.rules = entries.into_iter().flatten().collect();
        self
    }

    /// Build the linters for the files under `base_dir`, which `overrides`
    /// patterns are relative to.
    pub fn build(self, base_dir: &Path) -> Config {
        let overrides =
            self.overrides.into_iter().filter(ResolvedOverride::changes_rules).collect();
        Config::new(self.rules, overrides, base_dir)
    }

    /// The resolved options and rules, at `allow` for every rule that does not run.
    pub fn resolve_final_config_file(&self) -> LintConfigFile {
        let rule_configs = LintRules::new(
            RULES
                .iter()
                .map(|rule| {
                    let entry = rule_entry(&self.rules, rule)
                        .map(|(configured, enabled)| (configured, *enabled));
                    (rule.name().to_string(), rule_config(entry))
                })
                .collect(),
        );
        let RunOptions { deny_warnings, max_warnings, report_unused_suppressions } = self.options;
        let overrides = self
            .overrides
            .iter()
            .map(|resolved| LintOverride {
                files: resolved.files.clone(),
                exclude_files: resolved.exclude_files.clone(),
                rules: LintRules::new(
                    resolved
                        .rules
                        .iter()
                        .map(|(name, value)| {
                            let entry = value.as_ref().map(|configured| (configured, true));
                            ((*name).to_string(), rule_config(entry))
                        })
                        .collect(),
                ),
            })
            .collect();
        LintConfigFile {
            rules: rule_configs,
            overrides: Some(overrides),
            options: OptionsConfig {
                deny_warnings: Some(deny_warnings),
                max_warnings,
                report_unused_suppressions: Some(RuleSeverityConfig::from_severity(
                    report_unused_suppressions,
                )),
            },
            ..LintConfigFile::default()
        }
    }
}

fn resolve_override(config: LintOverride) -> Result<ResolvedOverride, ConfigBuilderError> {
    let LintOverride { files, exclude_files, rules: mut rule_configs } = config;
    let mut rules = Vec::new();
    for rule in RULES.iter() {
        if let Some(config) = rule_configs.remove(rule.name()) {
            let (configured, enabled) = configure_rule(rule, config)?;
            rules.push((rule.name(), enabled.then_some(configured)));
        }
    }
    reject_unknown_rules(&rule_configs)?;
    Ok(ResolvedOverride { files, exclude_files, rules })
}

/// Reject the first of `rule_configs` left after the built-in rules took theirs.
fn reject_unknown_rules(rule_configs: &LintRules) -> Result<(), ConfigBuilderError> {
    match rule_configs.keys().next() {
        Some(rule) => Err(ConfigBuilderError::UnknownRule(rule.clone())),
        None => Ok(()),
    }
}

/// The rule configured by `config`, and whether it runs.
fn configure_rule(
    rule: &RuleEnum,
    config: RuleConfig,
) -> Result<(RuleConfiguration, bool), ConfigBuilderError> {
    let (severity, settings) = match config {
        RuleConfig::Severity(severity) => (severity, None),
        RuleConfig::WithSettings(severity, settings) => (severity, Some(settings)),
    };
    if settings.is_some() && !rule.has_config() {
        return Err(ConfigBuilderError::UnexpectedSettings(rule.name()));
    }
    let value = settings.map_or(serde_json::Value::Null, serde_json::Value::Object);
    let configured = rule
        .from_configuration(value)
        .map_err(|error| ConfigBuilderError::InvalidSettings { rule: rule.name(), error })?;
    let severity = severity.severity();
    Ok((
        RuleConfiguration::new(configured, severity.unwrap_or(Severity::Warning)),
        severity.is_some(),
    ))
}

/// A rule's value as `lint.rules` writes it, at `allow` when the rule does not run.
fn rule_config(entry: Option<(&RuleConfiguration, bool)>) -> RuleConfig {
    let severity = entry.and_then(|(configured, enabled)| enabled.then(|| configured.severity()));
    let severity = RuleSeverityConfig::from_severity(severity);
    match entry.and_then(|(configured, _)| configured.rule().to_configuration()) {
        Some(serde_json::Value::Object(settings)) => RuleConfig::WithSettings(severity, settings),
        _ => RuleConfig::Severity(severity),
    }
}

const fn default_category_severity(category: RuleCategory) -> RuleSeverityConfig {
    match category {
        RuleCategory::Correctness => RuleSeverityConfig::Warn,
        _ => RuleSeverityConfig::Allow,
    }
}

#[derive(Debug)]
pub enum ConfigBuilderError {
    UnknownCategory(String),
    UnknownRule(String),
    /// Settings for a rule that takes none.
    UnexpectedSettings(&'static str),
    InvalidSettings {
        rule: &'static str,
        error: serde_json::Error,
    },
}

impl fmt::Display for ConfigBuilderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCategory(category) => write!(f, "unknown category {category:?}"),
            Self::UnknownRule(rule) => write!(f, "unknown rule {rule:?}"),
            Self::UnexpectedSettings(rule) => {
                write!(f, "rule {rule:?} has no settings")
            }
            Self::InvalidSettings { rule, error } => write!(f, "rule {rule:?}: {error}"),
        }
    }
}

impl std::error::Error for ConfigBuilderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidSettings { error, .. } => Some(error),
            Self::UnknownCategory(_) | Self::UnknownRule(_) | Self::UnexpectedSettings(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, path::Path};

    use robusta_allocator::Allocator;
    use robusta_diagnostics::Severity;
    use robusta_semantic::SemanticBuilder;
    use serde_json::json;

    use super::ConfigStoreBuilder;
    use crate::{
        LintFilter, LintFilterKind, RuleCategory,
        rules::{RULES, RuleEnum},
    };

    fn builder(lint: serde_json::Value) -> ConfigStoreBuilder {
        let lint = serde_json::from_value(lint).expect("lint config should deserialize");
        ConfigStoreBuilder::from_config(lint).expect("lint config should build")
    }

    /// The enabled rules of `lint` after `filters`, as `(id, severity)` pairs
    /// in the order the built config presents them.
    fn filtered(
        lint: &ConfigStoreBuilder,
        filters: &[LintFilter],
    ) -> Vec<(&'static str, Severity)> {
        lint.clone()
            .with_filters(filters)
            .build(Path::new(""))
            .rules()
            .iter()
            .map(|configured| (configured.rule().name(), configured.severity()))
            .collect()
    }

    fn kind(name: &str) -> LintFilterKind {
        LintFilterKind::from_name(name).expect("filter should name a rule")
    }

    fn deny(name: &str) -> LintFilter {
        LintFilter::deny(kind(name))
    }

    fn warn(name: &str) -> LintFilter {
        LintFilter::warn(kind(name))
    }

    fn allow(name: &str) -> LintFilter {
        LintFilter::allow(kind(name))
    }

    /// `-W`/`-D` upsert and `-A` removes, so a filter both re-grades a
    /// configured rule and enables one the config never mentioned.
    #[test]
    fn filters_upsert_on_warn_and_deny_and_remove_on_allow() {
        let lint = &builder(json!({
            "categories": { "correctness": "allow" },
            "rules": { "uppercase-long-suffix": "warn" },
        }));

        assert_eq!(filtered(lint, &[]), [("uppercase-long-suffix", Severity::Warning)]);
        // Re-grade a configured rule.
        assert_eq!(
            filtered(lint, &[deny("uppercase-long-suffix")]),
            [("uppercase-long-suffix", Severity::Error)]
        );
        // Enable one the config never mentioned, keeping the configured one.
        assert_eq!(
            filtered(lint, &[deny("modifier-order")]),
            [("modifier-order", Severity::Error), ("uppercase-long-suffix", Severity::Warning)]
        );
        // Remove a configured rule.
        assert_eq!(filtered(lint, &[allow("uppercase-long-suffix")]).len(), 0);
        // Allowing a rule that was never enabled is a no-op, not an error.
        assert_eq!(
            filtered(lint, &[allow("modifier-order")]),
            [("uppercase-long-suffix", Severity::Warning)]
        );
    }

    /// Each filter sees the previous one's result, which is the only thing
    /// that makes these two orderings mean different runs.
    #[test]
    fn filters_apply_in_order_so_a_later_one_overrides_an_earlier_one() {
        let lint = ConfigStoreBuilder::default();

        let style_except_one = filtered(&lint, &[deny("style"), allow("uppercase-long-suffix")]);
        assert_ne!(style_except_one.len(), 0);
        assert!(!style_except_one.iter().any(|(id, _)| *id == "uppercase-long-suffix"));

        let reversed = filtered(&lint, &[allow("uppercase-long-suffix"), deny("style")]);
        assert_eq!(
            reversed.len(),
            style_except_one.len() + 1,
            "reversing the flags should leave the allowed rule enabled"
        );
        assert!(reversed.contains(&("uppercase-long-suffix", Severity::Error)));

        // `-A all` clears the set, so what follows it is the whole rule set.
        assert_eq!(
            filtered(&lint, &[deny("all"), allow("all"), deny("uppercase-long-suffix")]),
            [("uppercase-long-suffix", Severity::Error)]
        );
    }

    #[test]
    fn a_category_filter_selects_exactly_its_category_and_all_selects_everything() {
        let lint = ConfigStoreBuilder::default();

        assert_eq!(filtered(&lint, &[warn("all")]).len(), RULES.len());
        for category in RuleCategory::ALL {
            let selected = filtered(&lint, &[allow("all"), warn(category.as_str())]);
            let expected = RULES
                .iter()
                .filter(|rule| rule.category() == category)
                .map(|rule| (rule.name(), Severity::Warning))
                .collect::<Vec<_>>();
            assert_eq!(selected, expected, "{} selected the wrong rules", category.as_str());
        }
    }

    /// Whatever order the filters arrive in, the enabled set stays in the
    /// registry's own order so diagnostics and `config` stay stable.
    #[test]
    fn filters_preserve_the_registry_order_of_the_enabled_set() {
        let lint = ConfigStoreBuilder::default();
        let registry = RULES.iter().map(RuleEnum::name).collect::<Vec<_>>();

        let forward = filtered(&lint, &[deny("all")]);
        let piecemeal =
            filtered(&lint, &registry.iter().rev().map(|id| deny(id)).collect::<Vec<_>>());

        assert_eq!(forward.iter().map(|(id, _)| *id).collect::<Vec<_>>(), registry);
        assert_eq!(piecemeal, forward);
    }

    #[test]
    fn only_correctness_rules_run_by_default_and_allow_turns_them_off() {
        let lint = builder(json!({}));
        assert_eq!(lint, ConfigStoreBuilder::default());

        let correctness = RULES
            .iter()
            .filter(|rule| rule.category() == RuleCategory::Correctness)
            .map(RuleEnum::name)
            .collect::<Vec<_>>();
        assert_eq!(
            filtered(&lint, &[]),
            correctness.iter().map(|rule| (*rule, Severity::Warning)).collect::<Vec<_>>()
        );

        let allowed = correctness.iter().map(|rule| (*rule, "allow")).collect::<BTreeMap<_, _>>();
        assert_eq!(filtered(&builder(json!({ "rules": allowed })), &[]), []);
    }

    #[test]
    fn categories_set_the_severity_of_their_rules() {
        let lint = builder(json!({
            "categories": { "correctness": "deny", "pedantic": "warn", "style": "warn" },
        }));
        let expected = RULES
            .iter()
            .filter_map(|rule| match rule.category() {
                RuleCategory::Correctness => Some((rule.name(), Severity::Error)),
                RuleCategory::Pedantic | RuleCategory::Style => {
                    Some((rule.name(), Severity::Warning))
                }
                RuleCategory::Suspicious => None,
            })
            .collect::<Vec<_>>();

        assert_eq!(filtered(&lint, &[]), expected);
    }

    #[test]
    fn rejects_unknown_names_and_invalid_settings() {
        for (lint, message) in [
            (json!({ "categories": { "correctnes": "warn" } }), "unknown category \"correctnes\""),
            (
                json!({ "rules": { "redundant-semicolon": "warn" } }),
                "unknown rule \"redundant-semicolon\"",
            ),
            (
                json!({ "rules": { "unused-local-variable": ["warn", { "ignore_pattern": "x" }] } }),
                "rule \"unused-local-variable\": unknown field `ignore_pattern`",
            ),
            (
                json!({ "rules": { "unused-local-variable": ["warn", { "ignore-pattern": "(" }] } }),
                "regex parse error",
            ),
            (
                json!({ "rules": { "unused-import": ["warn", { "ignore-pattern": "x" }] } }),
                "rule \"unused-import\" has no settings",
            ),
            (
                json!({ "rules": { "unused-import": ["warn", {}] } }),
                "rule \"unused-import\" has no settings",
            ),
        ] {
            let lint = serde_json::from_value(lint).expect("lint config should deserialize");
            let error = ConfigStoreBuilder::from_config(lint)
                .expect_err("an unknown name or invalid settings should fail")
                .to_string();
            assert!(error.contains(message), "{error}");
        }
    }

    const UNUSED: &str = "local variable `unused` is never read";
    const SPARE: &str = "local variable `spare` is never read";

    /// What `lint` reports in `A.java` for two unread locals, `unused` and `spare`.
    fn reported(lint: &ConfigStoreBuilder) -> Vec<String> {
        let source = "class A { void f() { String unused = g(); String spare = g(); } }";
        let allocator = Allocator::new();
        let parsed = robusta_parser::Source::from_str(source, &allocator).parse();
        let semantic = SemanticBuilder::new().build(&parsed.unit).semantic;
        lint.clone()
            .build(Path::new(""))
            .apply_overrides(Path::new("A.java"))
            .lint(&semantic)
            .iter()
            .map(|diagnostic| diagnostic.diagnostic().message.to_string())
            .collect()
    }

    /// The printed value of `rule`, after checking that the printed config builds `lint` again.
    fn printed(lint: &ConfigStoreBuilder, rule: &str) -> serde_json::Value {
        let config = serde_json::to_value(lint.resolve_final_config_file())
            .expect("lint config should serialize");
        assert_eq!(&builder(config.clone()), lint);
        config["rules"][rule].clone()
    }

    #[test]
    fn rules_set_severities_and_settings() {
        let lint = builder(json!({
            "rules": {
                "unused-import": "deny",
                "modifier-order": "warn",
                "unused-local-variable": ["warn", { "ignore-pattern": "^unused" }],
            },
        }));

        assert_eq!(
            filtered(&lint, &[]),
            [
                ("broken-null-check", Severity::Warning),
                ("duplicate-import", Severity::Warning),
                ("modifier-order", Severity::Warning),
                ("redundant-semicolons", Severity::Warning),
                ("unused-import", Severity::Error),
                ("unused-local-variable", Severity::Warning),
            ]
        );
        assert_eq!(reported(&lint), [SPARE]);
        let empty = builder(json!({ "rules": { "unused-local-variable": ["warn", {}] } }));
        assert_eq!(empty, builder(json!({ "rules": { "unused-local-variable": "warn" } })));
    }

    /// `-W` and `-D` keep the settings a rule was given, also at `allow`, and
    /// `-A` drops them.
    #[test]
    fn filters_keep_rule_settings_until_one_allows_the_rule() {
        let settings = json!({ "ignore-pattern": "^unused" });
        let [allowed, warned] = ["allow", "warn"].map(|severity| {
            builder(json!({ "rules": { "unused-local-variable": [severity, settings] } }))
        });
        let [allow, warn, deny] = [allow, warn, deny].map(|filter| filter("unused-local-variable"));

        for (lint, filters, severity, messages) in [
            (&warned, vec![], "warn", vec![SPARE]),
            (&warned, vec![deny], "deny", vec![SPARE]),
            (&allowed, vec![], "allow", vec![]),
            (&allowed, vec![warn], "warn", vec![SPARE]),
            (&allowed, vec![deny], "deny", vec![SPARE]),
        ] {
            let lint = lint.clone().with_filters(&filters);
            assert_eq!(reported(&lint), messages, "{severity} {filters:?}");
            assert_eq!(printed(&lint, "unused-local-variable"), json!([severity, settings]));
        }

        let reset = warned.with_filters(&[allow, deny]);
        assert_eq!(reported(&reset), [UNUSED, SPARE]);
        assert_eq!(printed(&reset, "unused-local-variable"), "deny");
    }

    #[test]
    fn an_allow_rule_with_settings_stays_off_in_files_an_override_matches() {
        let lint = builder(json!({
            "rules": { "unused-local-variable": ["allow", { "ignore-pattern": "^unused" }] },
            "overrides": [{ "files": ["A.java"], "rules": { "unused-import": "deny" } }],
        }));

        assert_eq!(reported(&lint), Vec::<String>::new());
    }
}
