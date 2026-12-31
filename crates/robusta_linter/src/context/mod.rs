// Directory adapted from https://github.com/oxc-project/oxc/tree/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_linter/src/context
use std::ops::Deref;

use robusta_diagnostics::{RobustaDiagnostic, Severity};
use robusta_semantic::Semantic;

use crate::WEBSITE_BASE_RULES_URL;
use crate::fixer::{Fix, FixKind, RuleFix, RuleFixer};
use crate::rule::{LintDiagnostic, RuleFixMeta};
use crate::utils::deletes_comment;

mod host;
pub use host::ContextHost;

/// The state of the file being linted and the metadata of one rule that runs on it.
pub struct LintContext<'ast, 'nodes> {
    /// Shared context independent of the rule being linted.
    host: &'nodes ContextHost<'ast, 'nodes>,
    rule_name: &'static str,
    /// What the running rule declared it can fix. Every edit reported through
    /// this context is checked against it.
    fix_capabilities: RuleFixMeta,
    severity: Severity,
}

impl<'ast> Deref for LintContext<'ast, '_> {
    type Target = Semantic<'ast>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.host.semantic
    }
}

impl<'ast> LintContext<'ast, '_> {
    pub const fn semantic(&self) -> &Semantic<'ast> {
        self.host.semantic
    }

    /// Report a lint rule violation at the configured severity.
    #[cold]
    #[inline(never)]
    pub fn diagnostic(&self, diagnostic: RobustaDiagnostic) {
        self.push(diagnostic, None);
    }

    /// Report a lint rule violation and provide a safe automatic fix.
    ///
    /// The closure takes a `RuleFixer` and returns the fix, or an empty one
    /// to report without a fix.
    pub fn diagnostic_with_fix<C, F>(&self, diagnostic: RobustaDiagnostic, fix: F)
    where
        C: Into<RuleFix>,
        F: FnOnce(RuleFixer<'ast>) -> C,
    {
        self.diagnostic_with_fix_of_kind(diagnostic, FixKind::SAFE_FIX, fix);
    }

    /// Report a lint rule violation and provide a fix of a specific kind.
    ///
    /// # Panics
    ///
    /// In debug builds, when the kind is empty or is not one the rule
    /// declared.
    pub fn diagnostic_with_fix_of_kind<C, F>(
        &self,
        diagnostic: RobustaDiagnostic,
        fix_kind: FixKind,
        fix: F,
    ) where
        C: Into<RuleFix>,
        F: FnOnce(RuleFixer<'ast>) -> C,
    {
        let rule_fix = fix(RuleFixer::new(fix_kind, self.source_text())).into();
        self.finish_create_fix(rule_fix, diagnostic);
    }

    /// Non-generic tail of the `diagnostic_with_fix*` family, compiled once.
    /// A fix that deletes a comment is unsafe.
    fn finish_create_fix(&self, rule_fix: RuleFix, diagnostic: RobustaDiagnostic) {
        let rule_fix = if rule_fix.kind() == FixKind::SAFE_FIX
            && deletes_comment(self.comments(), self.source_text(), rule_fix.edits(), &[])
        {
            rule_fix.unsafely()
        } else {
            rule_fix
        };
        let kind = rule_fix.kind();
        debug_assert!(
            kind.is_some(),
            "rule `{}` emitted a fix of no kind; report it without one instead",
            self.rule_name,
        );
        debug_assert!(
            self.fix_capabilities.supports_fix(kind),
            "Rule `{}` does not support this fix kind. Did you forget to update `fix:` in \
             declare_robusta_lint?\n\tSupported fix kinds: {}\n\tAttempted fix kind: {}",
            self.rule_name,
            self.fix_capabilities.fix_kind().as_str(),
            kind.as_str(),
        );
        let fix = (!rule_fix.is_empty()).then(|| rule_fix.into_fix(self.source_text()));
        self.push(diagnostic, fix);
    }

    fn push(&self, diagnostic: RobustaDiagnostic, fix: Option<Fix>) {
        let span = diagnostic.primary_span();
        if self.host.suppressions.contains(self.rule_name, span.start) {
            return;
        }
        let diagnostic = diagnostic
            .with_severity(self.severity)
            .with_error_code(self.rule_name)
            .with_url(format!("{WEBSITE_BASE_RULES_URL}/{}", self.rule_name));
        self.host.push_diagnostic(LintDiagnostic { diagnostic, span, fix, ignore_fix: None });
    }
}

#[cfg(test)]
mod tests {
    use robusta_allocator::Allocator;
    use robusta_semantic::SemanticBuilder;
    use robusta_span::Span;

    use super::*;
    use crate::{LintDiagnostic, disable_directives::Suppressions};

    /// Emit `kind` from a rule that declared `declared`, and return the fixes
    /// that reached the sink.
    fn emit(declared: RuleFixMeta, kind: FixKind) -> Vec<LintDiagnostic> {
        const SOURCE: &str = "class A {}";
        let allocator = Allocator::new();
        let parsed = robusta_parser::Source::from_str(SOURCE, &allocator).parse();
        let semantic = SemanticBuilder::new().build(&parsed.unit).semantic;
        let suppressions = Suppressions::new(&semantic);
        let host = ContextHost::new(&semantic, &suppressions);
        let context = LintContext {
            host: &host,
            rule_name: "test-rule",
            fix_capabilities: declared,
            severity: Severity::Warning,
        };
        context.diagnostic_with_fix_of_kind(
            RobustaDiagnostic::warn("test").with_label(Span::new(0, 1)),
            kind,
            |fixer| fixer.delete_range(Span::new(0, 1)),
        );
        host.into_diagnostics()
    }

    #[test]
    #[should_panic(expected = "Attempted fix kind: unsafe_fix")]
    fn emitting_an_undeclared_kind_panics() {
        emit(RuleFixMeta::Fixable(FixKind::SAFE_FIX), FixKind::UNSAFE_FIX);
    }

    #[test]
    #[should_panic(expected = "emitted a fix of no kind")]
    fn an_edit_must_name_a_kind() {
        emit(RuleFixMeta::Fixable(FixKind::SAFE_FIX), FixKind::NONE);
    }

    #[test]
    fn a_declared_kind_passes() {
        let diagnostics = emit(RuleFixMeta::Conditional(FixKind::ALL), FixKind::UNSAFE_FIX);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].fix().map(|fix| fix.kind), Some(FixKind::UNSAFE_FIX));
    }

    #[test]
    fn a_diagnostic_links_to_its_rule_page() {
        let diagnostics = emit(RuleFixMeta::Fixable(FixKind::SAFE_FIX), FixKind::SAFE_FIX);
        assert_eq!(
            diagnostics[0].diagnostic().url.as_deref(),
            Some("https://robusta.rs/docs/guide/usage/linter/rules/test-rule")
        );
    }
}
