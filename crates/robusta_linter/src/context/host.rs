// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_linter/src/context/host.rs
use std::cell::RefCell;

use robusta_diagnostics::Severity;
use robusta_semantic::Semantic;

use super::LintContext;
use crate::{LintDiagnostic, disable_directives::Suppressions, rules::RuleEnum};

/// The state of a file being linted, shared by the contexts of its rules.
pub struct ContextHost<'ast, 'nodes> {
    pub(super) semantic: &'nodes Semantic<'ast>,
    pub(super) suppressions: &'nodes Suppressions<'ast, 'nodes>,
    /// Diagnostics of all rules, in the order they were reported.
    diagnostics: RefCell<Vec<LintDiagnostic>>,
}

impl<'ast, 'nodes> ContextHost<'ast, 'nodes> {
    pub(crate) fn new(
        semantic: &'nodes Semantic<'ast>,
        suppressions: &'nodes Suppressions<'ast, 'nodes>,
    ) -> Self {
        Self { semantic, suppressions, diagnostics: RefCell::new(Vec::new()) }
    }

    /// Add a diagnostic to the end of the list of diagnostics.
    pub(super) fn push_diagnostic(&self, diagnostic: LintDiagnostic) {
        self.diagnostics.borrow_mut().push(diagnostic);
    }

    /// Take ownership of all diagnostics collected during linting.
    pub(crate) fn into_diagnostics(self) -> Vec<LintDiagnostic> {
        self.diagnostics.into_inner()
    }

    /// Creates a new [`LintContext`] for a specific rule.
    pub(crate) fn spawn(&self, rule: &RuleEnum, severity: Severity) -> LintContext<'ast, '_> {
        LintContext { host: self, rule_name: rule.name(), fix_capabilities: rule.fix(), severity }
    }
}
