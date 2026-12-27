#![expect(clippy::self_named_module_files)] // for rules.rs

use robusta_ast::AstType;
use robusta_semantic::Semantic;

mod config;
mod context;
mod disable_directives;
mod fixer;
mod options;
mod rule;
pub mod rules;
mod suppression_pruner;
pub mod table;
#[cfg(test)]
mod tester;
mod timing;
mod utils;

mod generated {
    mod rule_runner_impls;
    pub mod rules_enum;
}

use context::ContextHost;
use disable_directives::Suppressions;
use timing::RuleTimings;

pub use config::{
    Config, ConfigBuilderError, ConfigStoreBuilder, LintCategories, LintConfigFile, LintOverride,
    LintRules, OptionsConfig, RuleConfig, RunOptions,
};
pub use context::LintContext;
pub use disable_directives::UNUSED_SUPPRESSION_ID;
pub use fixer::{Fix, FixError, FixKind, FixResult, apply_fixes, apply_safe_fixes};
pub use options::{LintFilter, LintFilterKind, LintOptions, RuleSeverityConfig};
pub use rule::{
    LintDiagnostic, Rule, RuleCategory, RuleConfiguration, RuleFixMeta, RuleMeta, RuleRunner,
};
pub use timing::{RuleTimingRecord, RuleTimingStore};

// Adapted from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/crates/oxc_linter/src/lib.rs
/// Base URL for the documentation, used to generate rule documentation URLs when a diagnostic is reported.
pub const WEBSITE_BASE_RULES_URL: &str = "https://robusta.rs/docs/guide/usage/linter/rules";

/// The rule dispatcher for one parsed source file.
#[derive(Debug)]
pub struct Linter {
    rules: Vec<RuleConfiguration>,
    /// `buckets[ty]` = indices into `rules`, in registry order, of the rules
    /// that run on nodes of that [`AstType`].
    buckets: Vec<Vec<usize>>,
}

impl Linter {
    pub fn new(rules: impl IntoIterator<Item = RuleConfiguration>) -> Self {
        let rules: Vec<_> = rules.into_iter().collect();
        let mut buckets = vec![Vec::new(); AstType::COUNT];
        for (index, configured) in rules.iter().enumerate() {
            match configured.rule().types_info() {
                Some(types) => {
                    for ty in AstType::ALL {
                        if types.has(ty) {
                            buckets[ty as usize].push(index);
                        }
                    }
                }
                None => {
                    for bucket in &mut buckets {
                        bucket.push(index);
                    }
                }
            }
        }
        Self { rules, buckets }
    }

    /// Whether no rules are enabled.
    ///
    /// A caller can then skip linting, unless its [`LintOptions`] report unused
    /// suppressions.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The number of enabled rules.
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    /// The enabled rules and their severities, in registry order.
    pub fn rules(&self) -> &[RuleConfiguration] {
        &self.rules
    }

    /// Run each node, in preorder, through the rules that run on its kind.
    pub fn lint(&self, semantic: &Semantic<'_>) -> Vec<LintDiagnostic> {
        self.lint_with_options(semantic, LintOptions::default())
    }

    /// Run enabled rules and optionally append suppression-hygiene diagnostics.
    pub fn lint_with_options(
        &self,
        semantic: &Semantic<'_>,
        options: LintOptions<'_>,
    ) -> Vec<LintDiagnostic> {
        let suppressions = Suppressions::new(semantic);
        let mut diagnostics = if options.timings.is_some() {
            self.run_rules::<true>(semantic, &suppressions, options.timings)
        } else {
            self.run_rules::<false>(semantic, &suppressions, None)
        };
        if let Some(severity) = options.report_unused_suppressions {
            diagnostics.extend(suppressions.unused_diagnostics(severity));
        }
        diagnostics
    }

    /// The dispatch loop.
    ///
    /// `TIMINGS` is a const parameter, so an untimed run compiles without the
    /// clock reads, scratch vector, and merge instead of branching per rule call.
    pub(crate) fn run_rules<'ast, const TIMINGS: bool>(
        &self,
        semantic: &Semantic<'ast>,
        suppressions: &Suppressions<'ast, '_>,
        timings: Option<&RuleTimingStore>,
    ) -> Vec<LintDiagnostic> {
        let mut diagnostics = Vec::new();
        let mut measurements = TIMINGS.then(|| RuleTimings::new(self.rules.len()));
        for node in semantic.nodes().iter() {
            for &rule_index in &self.buckets[node.kind().ty() as usize] {
                let configured = &self.rules[rule_index];
                let rule = configured.rule();
                let mut context = LintContext {
                    host: ContextHost { semantic, suppressions, diagnostics: &mut diagnostics },
                    rule_name: rule.name(),
                    fix_capabilities: rule.fix(),
                    severity: configured.severity(),
                };
                if TIMINGS {
                    measurements
                        .as_mut()
                        .expect("the timed dispatch loop allocates its measurements")
                        .stat(rule_index)
                        .time(|| rule.run(node, &mut context));
                } else {
                    rule.run(node, &mut context);
                }
            }
        }
        if TIMINGS {
            measurements.expect("the timed dispatch loop allocates its measurements").merge_into(
                timings.expect("the timed dispatch loop is selected by a timing store"),
                self.rules.iter().map(|configured| configured.rule().name()),
            );
        }
        diagnostics
    }
}

#[cfg(test)]
mod tests {
    use robusta_allocator::Allocator;
    use robusta_diagnostics::Severity;
    use robusta_semantic::SemanticBuilder;

    use super::*;
    use crate::rules::RuleEnum;

    /// Triggers every built-in rule, so the two dispatches are compared on real
    /// findings. In `scan`, `unused-local-variable` reports the pattern variable
    /// and must skip the loop variable, resource, and catch parameter, whose
    /// node kinds it does not run on.
    const FIXTURE: &str = "
import java.util.List;
import java.util.Map;
import java.util.Map;

public final class Example {
    static final long COUNT = 10l;;

    Example() {
        super();
        int unused = 1;
        Runnable action = () -> {
            return;
        };
        java.util.function.Function<Integer, Integer> same = (value) -> {
            return value;
        };
    }

    static boolean isBlank(String text) {
        return text == null && text.isEmpty();
    }

    final static void print(List<String> values) {
        for (String value : values) {
            System.out.println(value);
        }
        ;
    }

    static void scan(List<String> values, Object candidate) {
        for (String staleItem : values) {
        }
        try (AutoCloseable staleResource = open()) {
        } catch (Exception failure) {
        }
        if (candidate instanceof String staleText) {
        }
    }
}
";

    /// The pre-bucketing reference dispatch: every rule tests every node.
    fn full_dispatch(linter: &Linter, semantic: &Semantic<'_>) -> Vec<LintDiagnostic> {
        let suppressions = Suppressions::new(semantic);
        let mut diagnostics = Vec::new();
        for node in semantic.nodes().iter() {
            for configured in &linter.rules {
                let rule = configured.rule();
                let mut context = LintContext {
                    host: ContextHost {
                        semantic,
                        suppressions: &suppressions,
                        diagnostics: &mut diagnostics,
                    },
                    rule_name: rule.name(),
                    fix_capabilities: rule.fix(),
                    severity: configured.severity(),
                };
                rule.run(node, &mut context);
            }
        }
        diagnostics
    }

    #[test]
    fn bucketed_dispatch_matches_full_dispatch() {
        let allocator = Allocator::new();
        let parsed = robusta_parser::Source::from_str(FIXTURE, &allocator).parse();
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let unit = &parsed.unit;
        let semantic = SemanticBuilder::new().build(unit).semantic;

        let linter = Linter::new(
            rules::RULES
                .iter()
                .cloned()
                .map(|rule| RuleConfiguration::new(rule, Severity::Warning)),
        );
        let bucketed = linter.lint(&semantic);
        let full = full_dispatch(&linter, &semantic);

        assert_eq!(format!("{bucketed:#?}"), format!("{full:#?}"));

        let mut reported: Vec<_> = bucketed
            .iter()
            .filter_map(|diagnostic| diagnostic.diagnostic().code.as_deref())
            .collect();
        reported.sort_unstable();
        reported.dedup();
        let mut declared: Vec<_> = rules::RULES.iter().map(RuleEnum::name).collect();
        declared.sort_unstable();
        assert_eq!(reported, declared, "fixture must trigger every built-in rule");
    }

    /// The dispatch loop reads a `RuleEnum` for every rule call, so a rule boxes its settings.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn rule_enum_fits_in_two_words() {
        assert_eq!(size_of::<RuleEnum>(), 16);
    }
}
