use robusta_allocator::Allocator;
use robusta_diagnostics::{Error, Severity, reporter::Info};
use robusta_semantic::SemanticBuilder;

use crate::{
    FixKind, LintDiagnostic, Linter, RuleConfiguration, apply_fixes, apply_safe_fixes,
    rules::{RuleEnum, find_builtin_rule},
};

/// Runs one rule at `Warning` severity against standalone Java sources.
pub struct Tester {
    rule_name: &'static str,
    configuration: serde_json::Value,
}

impl Tester {
    pub(crate) fn new(rule_name: &'static str) -> Self {
        Self { rule_name, configuration: serde_json::Value::Null }
    }

    /// Change the rule configuration.
    pub(crate) fn configured(self, configuration: serde_json::Value) -> Self {
        Self { configuration, ..self }
    }

    fn lint(&self, source: &str) -> Vec<LintDiagnostic> {
        let rule = find_rule(self.rule_name)
            .from_configuration(self.configuration.clone())
            .expect("the tested configuration is valid");
        let diagnostics = lint_source([rule], source);
        for diagnostic in &diagnostics {
            assert_eq!(diagnostic.diagnostic().code.as_deref(), Some(self.rule_name));
            assert_eq!(diagnostic.diagnostic().severity, Severity::Warning);
        }
        diagnostics
    }

    /// Assert the rule reports nothing for `source`.
    pub(crate) fn passes(&self, source: &str) {
        let diagnostics = self.lint(source);
        assert!(diagnostics.is_empty(), "expected no diagnostics, got {diagnostics:?}");
    }

    /// Render the diagnostics for `source`.
    pub(crate) fn reports(&self, source: &str) -> String {
        let diagnostics = self.lint(source);
        assert!(!diagnostics.is_empty(), "expected diagnostics");
        render(source, &diagnostics)
    }

    /// Assert the safe fixes turn `source` into `expected`, and render the
    /// diagnostics for a snapshot.
    ///
    /// `expected` is exact because fixed code can start or end in whitespace
    /// an inline snapshot cannot pin.
    pub(crate) fn fixes(&self, source: &str, expected: &str) -> String {
        let diagnostics = self.lint(source);
        assert!(!diagnostics.is_empty(), "expected diagnostics with fixes");
        let safe_fixes = diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.fix().is_some_and(|fix| fix.kind == FixKind::SAFE_FIX))
            .count();
        let fixed = apply_safe_fixes(source, &diagnostics).expect("rule fixes should be valid");
        assert_eq!(fixed.applied, safe_fixes);
        assert_eq!(fixed.skipped_overlapping, 0);
        assert_eq!(fixed.code, expected);
        assert!(self.lint(&fixed.code).is_empty(), "fixed source must lint clean");
        render(source, &diagnostics)
    }

    /// Assert `source` is reported without a fix.
    pub(crate) fn reports_without_fix(&self, source: &str) {
        let diagnostics = self.lint(source);
        assert!(!diagnostics.is_empty(), "expected diagnostics");
        assert!(
            diagnostics.iter().all(|diagnostic| diagnostic.fix().is_none()),
            "expected no fixes, got {diagnostics:?}"
        );
    }

    /// Returns the applied count, skipped overlaps, and fixed code.
    fn apply_kind(&self, kind: FixKind, source: &str) -> (usize, usize, String) {
        let diagnostics = self.lint(source);
        let fixed = apply_fixes(source, &diagnostics, kind).expect("rule fixes should be valid");
        (fixed.applied, fixed.skipped_overlapping, fixed.code.into_owned())
    }

    /// Assert `--fix --unsafe-fixes` turns `source` into `expected`.
    pub(crate) fn fixes_unsafe(&self, source: &str, expected: &str) {
        let kind = FixKind::ALL;
        let (applied, skipped, fixed) = self.apply_kind(kind, source);
        assert!(applied >= 1, "expected at least one applied fix");
        assert_eq!(skipped, 0, "expected no skipped overlapping edits");
        assert_eq!(fixed, expected);
        let (_, _, again) = self.apply_kind(kind, &fixed);
        assert_eq!(again, fixed, "fix must be idempotent");
    }

    /// Assert `source` is reported with unsafe fixes alone: `--fix` leaves it
    /// unchanged and `--fix --unsafe-fixes` turns it into `expected`.
    pub(crate) fn fixes_only_unsafely(&self, source: &str, expected: &str) {
        let diagnostics = self.lint(source);
        assert!(!diagnostics.is_empty(), "expected diagnostics");
        assert!(
            diagnostics.iter().all(|diagnostic| diagnostic
                .fix()
                .is_none_or(|fix| fix.kind == FixKind::UNSAFE_FIX)),
            "expected unsafe fixes alone, got {diagnostics:?}"
        );
        self.fix_leaves_unchanged(FixKind::SAFE_FIX, source);
        self.fixes_unsafe(source, expected);
    }

    /// Assert no `kind` fix applies to `source`.
    pub(crate) fn fix_leaves_unchanged(&self, kind: FixKind, source: &str) {
        let (applied, _, fixed) = self.apply_kind(kind, source);
        assert_eq!(applied, 0, "expected no fix of this kind");
        assert_eq!(fixed, source);
    }

    /// Assert the fixes of `kind` alone turn `source` into `expected`.
    pub(crate) fn fixes_only(&self, kind: FixKind, source: &str, expected: &str) {
        let (_, skipped, fixed) = self.apply_kind(kind, source);
        assert_eq!(skipped, 0, "expected no skipped overlapping edits");
        assert_eq!(fixed, expected);
    }

    /// Assert repeated `kind` passes turn `source` into `expected`.
    ///
    /// Overlapping edits need more than one pass.
    pub(crate) fn fixes_to_fixpoint(&self, kind: FixKind, source: &str, expected: &str) {
        let mut current = source.to_owned();
        for _ in 0..8 {
            let (_, _, next) = self.apply_kind(kind, &current);
            if next == current {
                break;
            }
            current = next;
        }
        assert_eq!(current, expected);
        let (_, _, again) = self.apply_kind(kind, &current);
        assert_eq!(again, current, "converged source must be a fixpoint");
    }
}

/// Lint `source` with `rules` at `Warning` severity, for fixes that meet in one pass.
pub fn lint_together(rule_names: &[&str], source: &str) -> Vec<LintDiagnostic> {
    lint_source(rule_names.iter().map(|name| find_rule(name).clone()), source)
}

fn find_rule(name: &str) -> &'static RuleEnum {
    find_builtin_rule(name).unwrap_or_else(|| panic!("no rule is named `{name}`"))
}

/// Lint `source`, which must parse and analyze without errors, at `Warning` severity.
fn lint_source(rules: impl IntoIterator<Item = RuleEnum>, source: &str) -> Vec<LintDiagnostic> {
    let allocator = Allocator::new();
    let parsed = robusta_parser::Source::from_str(source, &allocator).parse();
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let ret = SemanticBuilder::new().build(&parsed.unit);
    assert!(ret.diagnostics.is_empty(), "{:?}", ret.diagnostics);
    Linter::new(rules.into_iter().map(|rule| RuleConfiguration::new(rule, Severity::Warning)))
        .lint(&ret.semantic)
}

/// Render each diagnostic on one line with its flagged source text.
fn render(source: &str, diagnostics: &[LintDiagnostic]) -> String {
    use std::fmt::Write;

    let mut out = String::new();
    for diagnostic in diagnostics {
        let error: Error = diagnostic.diagnostic().clone().with_source_code(source.to_owned());
        let Info { start, rule_id, .. } = Info::new(&error);
        let _ = writeln!(
            out,
            "{}:{}: warning[{}]: {} ({:?})",
            start.line,
            start.column,
            rule_id.unwrap_or_default(),
            diagnostic.diagnostic().message,
            diagnostic.span().source_text(source),
        );
    }
    out
}
