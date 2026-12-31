use std::path::PathBuf;

use robusta_linter::{
    FixKind, LintDiagnostic, RuleSeverityConfig,
    rules::{self, RuleEnum},
};
use rustc_hash::FxHashMap;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use tower_lsp_server::gen_lsp_types::DiagnosticSeverity;

use crate::command::ConfigOptions;

/// The options that an editor sets for one workspace folder.
///
/// An option without a valid value has its default.
#[derive(Debug, PartialEq, Eq)]
pub struct ServerOptions {
    /// Path to the configuration file, relative to the workspace folder. Similar to `--config`.
    /// An empty string is treated as unset.
    pub config_path: Option<PathBuf>,
    /// Similar to `--no-nested-config`.
    pub disable_nested_config: bool,
    /// What kind of fixes to offer.
    pub fix_kind: LintFixKindFlag,
    pub format_enable: bool,
    pub lint_enable: bool,
    pub rules_customization: RulesCustomization,
    /// When to send diagnostics to a client that does not request them.
    pub run: Run,
    /// Overrides the configuration's `report-unused-suppressions` if set.
    pub unused_suppressions: Option<RuleSeverityConfig>,
}

impl From<&Value> for ServerOptions {
    fn from(options: &Value) -> Self {
        fn get<T: DeserializeOwned>(options: &Value, key: &str) -> Option<T> {
            T::deserialize(options.get(key)?).ok()
        }

        Self {
            config_path: get(options, "configPath")
                .filter(|path: &PathBuf| !path.as_os_str().is_empty()),
            disable_nested_config: get(options, "disableNestedConfig").unwrap_or(false),
            fix_kind: get(options, "fixKind").unwrap_or_default(),
            format_enable: get(options, "format.enable").unwrap_or(true),
            lint_enable: get(options, "lint.enable").unwrap_or(true),
            rules_customization: get(options, "rulesCustomization").unwrap_or_default(),
            run: get(options, "run").unwrap_or_default(),
            unused_suppressions: get(options, "unusedSuppressions"),
        }
    }
}

impl ServerOptions {
    /// The command line's options that select the same configuration.
    pub fn config_options(&self) -> ConfigOptions {
        ConfigOptions {
            config: self.config_path.clone(),
            no_nested_config: self.disable_nested_config,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Run {
    OnSave,
    #[default]
    OnType,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LintFixKindFlag {
    None,
    Safe,
    #[default]
    Unsafe,
}

impl From<LintFixKindFlag> for FixKind {
    fn from(flag: LintFixKindFlag) -> Self {
        match flag {
            LintFixKindFlag::None => Self::NONE,
            LintFixKindFlag::Safe => Self::SAFE_FIX,
            LintFixKindFlag::Unsafe => Self::ALL,
        }
    }
}

/// Settings for individual rules, which change how the editor shows and fixes their findings.
#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(from = "FxHashMap<String, Value>")]
pub struct RulesCustomization {
    rules: FxHashMap<&'static str, RuleCustomization>,
}

impl From<FxHashMap<String, Value>> for RulesCustomization {
    /// Skips the settings of an unknown rule, and invalid ones.
    fn from(rules: FxHashMap<String, Value>) -> Self {
        let rules = rules
            .into_iter()
            .filter_map(|(name, settings)| {
                let name = rules::find_builtin_rule(&name).map(RuleEnum::name)?;
                Some((name, RuleCustomization::deserialize(settings).ok()?))
            })
            .collect();
        Self { rules }
    }
}

impl RulesCustomization {
    /// Whether the editor shows a finding.
    pub fn shows(&self, finding: &LintDiagnostic) -> bool {
        self.customized_severity(finding) != Some(RuleCustomizationSeverity::Off)
    }

    /// The severity that a finding shows with instead of its own.
    pub fn severity(&self, finding: &LintDiagnostic) -> Option<DiagnosticSeverity> {
        self.customized_severity(finding)?.lsp_severity()
    }

    fn customized_severity(&self, finding: &LintDiagnostic) -> Option<RuleCustomizationSeverity> {
        self.rules.get(finding.diagnostic().code.as_deref()?)?.severity
    }

    /// The rules that an action that applies every fix leaves alone.
    pub fn unfixed_rules(&self) -> impl Iterator<Item = &'static str> {
        self.rules.iter().filter(|(_, rule)| !rule.is_fixed()).map(|(&name, _)| name)
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct RuleCustomization {
    severity: Option<RuleCustomizationSeverity>,
    autofix: Option<bool>,
}

impl RuleCustomization {
    fn is_fixed(&self) -> bool {
        self.autofix != Some(false) && self.severity != Some(RuleCustomizationSeverity::Off)
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum RuleCustomizationSeverity {
    Error,
    Warn,
    Info,
    Hint,
    Off,
}

impl RuleCustomizationSeverity {
    /// `None` for a finding that does not show.
    fn lsp_severity(self) -> Option<DiagnosticSeverity> {
        match self {
            Self::Error => Some(DiagnosticSeverity::Error),
            Self::Warn => Some(DiagnosticSeverity::Warning),
            Self::Info => Some(DiagnosticSeverity::Information),
            Self::Hint => Some(DiagnosticSeverity::Hint),
            Self::Off => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use robusta_linter::RuleSeverityConfig;
    use rustc_hash::FxHashMap;
    use serde_json::{Value, json};

    use super::{
        LintFixKindFlag, RuleCustomization, RuleCustomizationSeverity, RulesCustomization, Run,
        ServerOptions,
    };

    #[test]
    fn test_valid_options() {
        let options = ServerOptions::from(&json!({
            "configPath": "./custom.yaml",
            "disableNestedConfig": true,
            "fixKind": "safe",
            "format.enable": false,
            "lint.enable": false,
            "rulesCustomization": { "unused-import": { "severity": "hint", "autofix": false } },
            "run": "onSave",
            "unusedSuppressions": "warn",
        }));

        let unused_import = RuleCustomization {
            severity: Some(RuleCustomizationSeverity::Hint),
            autofix: Some(false),
        };
        assert_eq!(
            options,
            ServerOptions {
                config_path: Some("./custom.yaml".into()),
                disable_nested_config: true,
                fix_kind: LintFixKindFlag::Safe,
                format_enable: false,
                lint_enable: false,
                rules_customization: RulesCustomization {
                    rules: FxHashMap::from_iter([("unused-import", unused_import)]),
                },
                run: Run::OnSave,
                unused_suppressions: Some(RuleSeverityConfig::Warn),
            }
        );
    }

    #[test]
    fn test_invalid_options_have_their_defaults() {
        let default = ServerOptions {
            config_path: None,
            disable_nested_config: false,
            fix_kind: LintFixKindFlag::Unsafe,
            format_enable: true,
            lint_enable: true,
            rules_customization: RulesCustomization::default(),
            run: Run::OnType,
            unused_suppressions: None,
        };
        for options in [
            Value::Null,
            json!({}),
            json!("onSave"),
            json!({ "configPath": "", "unusedSuppressions": null, "unknown": true }),
            json!({
                "configPath": 1,
                "disableNestedConfig": "true",
                "fixKind": "all",
                "format.enable": 0,
                "lint.enable": null,
                "rulesCustomization": ["unused-import"],
                "run": "never",
                "unusedSuppressions": "error",
            }),
        ] {
            assert_eq!(ServerOptions::from(&options), default, "{options}");
        }

        // One invalid option leaves the others.
        let options = ServerOptions::from(&json!({ "fixKind": "all", "run": "onSave" }));
        assert_eq!(options, ServerOptions { run: Run::OnSave, ..default });
    }

    #[test]
    fn test_invalid_rules_are_skipped() {
        let options = ServerOptions::from(&json!({ "rulesCustomization": {
            "unknown": { "severity": "off" },
            "redundant-semicolons": { "severity": "fatal" },
            "unused-import": {},
        } }));
        let rules = options.rules_customization.rules;
        assert_eq!(rules.keys().collect::<Vec<_>>(), [&"unused-import"]);
    }
}
