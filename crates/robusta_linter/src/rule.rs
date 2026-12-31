// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_linter/src/rule.rs

use std::fmt;

use robusta_diagnostics::{RobustaDiagnostic, Severity};
use robusta_semantic::{AstNode, AstTypesBitset};
use robusta_span::Span;

use crate::context::LintContext;
use crate::fixer::{Fix, FixKind};
use crate::rules::RuleEnum;

/// One diagnostic and its optional source edits.
#[derive(Debug, Clone)]
pub struct LintDiagnostic {
    pub(crate) diagnostic: RobustaDiagnostic,
    pub(crate) span: Span,
    pub(crate) fix: Option<Fix>,
    pub(crate) ignore_fix: Option<Fix>,
}

impl LintDiagnostic {
    pub const fn diagnostic(&self) -> &RobustaDiagnostic {
        &self.diagnostic
    }

    /// The diagnostic's primary span, resolved once for suppressions and reporters.
    pub const fn span(&self) -> Span {
        self.span
    }

    pub const fn fix(&self) -> Option<&Fix> {
        self.fix.as_ref()
    }

    /// The edit that silences the diagnostic, with [`LintOptions::with_ignore_fixes`](crate::LintOptions).
    pub const fn ignore_fix(&self) -> Option<&Fix> {
        self.ignore_fix.as_ref()
    }
}

impl From<LintDiagnostic> for RobustaDiagnostic {
    fn from(diagnostic: LintDiagnostic) -> Self {
        diagnostic.diagnostic
    }
}

/// Broad grouping of a rule's concern. Each rule takes the first category that
/// fits every finding it reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleCategory {
    /// Code that is wrong, or a variable, declaration, or statement that does
    /// nothing and does not write out what Java does implicitly.
    Correctness,
    /// Code that is probably wrong but can be intended.
    Suspicious,
    /// A declaration or statement that writes out what Java does implicitly.
    Pedantic,
    /// Code that Java can write in a shorter or more conventional form.
    Style,
}

impl RuleCategory {
    /// Every category, in declaration order, for frontends that list them.
    pub const ALL: [Self; 4] = [Self::Correctness, Self::Suspicious, Self::Pedantic, Self::Style];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Correctness => "correctness",
            Self::Suspicious => "suspicious",
            Self::Pedantic => "pedantic",
            Self::Style => "style",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Correctness => {
                "Code that is wrong, or a variable, declaration, or statement that does nothing and does not write out what Java does implicitly."
            }
            Self::Suspicious => "Code that is probably wrong but can be intended.",
            Self::Pedantic => {
                "A declaration or statement that writes out what Java does implicitly."
            }
            Self::Style => "Code that Java can write in a shorter or more conventional form.",
        }
    }

    /// The category a user-facing name selects, or `None` when none does.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|category| category.as_str() == name)
    }
}

impl fmt::Display for RuleCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Correctness => "Correctness",
            Self::Suspicious => "Suspicious",
            Self::Pedantic => "Pedantic",
            Self::Style => "Style",
        })
    }
}

/// The fixes a rule declares in its `declare_robusta_lint!` declaration.
///
/// Its [`FixKind`] is an inventory, not a ceiling: it names every kind the rule
/// emits, and [`LintContext`] checks each emitted edit against it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleFixMeta {
    /// The rule reports only.
    #[default]
    None,
    /// A fix is available for some violations, but not all.
    Conditional(FixKind),
    /// A fix is available for every violation the rule reports.
    Fixable(FixKind),
}

impl RuleFixMeta {
    /// The kinds this rule may emit, or [`FixKind::NONE`].
    ///
    /// # Panics
    ///
    /// In debug builds, when a rule declares a fix with no kind.
    #[must_use]
    pub fn fix_kind(self) -> FixKind {
        match self {
            Self::Conditional(kind) | Self::Fixable(kind) => {
                debug_assert!(
                    kind.is_some(),
                    "a rule declared a fix with no kind; use `RuleFixMeta::None` if it has none"
                );
                kind
            }
            Self::None => FixKind::NONE,
        }
    }

    /// Whether the rule offers any edit, unsafe fixes included.
    #[must_use]
    pub const fn has_fix(self) -> bool {
        matches!(self, Self::Fixable(_) | Self::Conditional(_))
    }

    pub fn emoji(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Conditional(kind) | Self::Fixable(kind) => Some(kind.emoji()),
        }
    }

    /// Whether this rule declared that it may emit an edit of `kind`.
    #[must_use]
    pub fn supports_fix(self, kind: FixKind) -> bool {
        self.fix_kind().contains(kind)
    }

    /// Stable user-facing name used by configuration docs and CLI metadata.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Conditional(kind) => match kind {
                FixKind::SAFE_FIX => "conditional_fix",
                FixKind::UNSAFE_FIX => "conditional_unsafe_fix",
                FixKind::ALL => "conditional_safe_fix_or_unsafe_fix",
                _ => "conditional_unknown",
            },
            Self::Fixable(kind) => match kind {
                FixKind::SAFE_FIX => "fixable_fix",
                FixKind::UNSAFE_FIX => "fixable_unsafe_fix",
                FixKind::ALL => "fixable_safe_fix_or_unsafe_fix",
                _ => "fixable_unknown",
            },
        }
    }
}

impl fmt::Display for RuleFixMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The metadata half of a rule, implemented by its `declare_robusta_lint!` declaration.
pub trait RuleMeta {
    /// The rule's name in config keys and diagnostics.
    const NAME: &'static str;

    const CATEGORY: RuleCategory;

    /// What fixes the rule can attach.
    const FIX: RuleFixMeta = RuleFixMeta::None;

    /// Whether the rule takes settings.
    const HAS_CONFIG: bool = false;

    fn documentation() -> &'static str;

    fn config_schema(
        _generator: &mut schemars::SchemaGenerator,
    ) -> Option<schemars::schema::Schema> {
        None
    }

    /// The version of Robusta in which this rule was first available.
    ///
    /// Set via `version = "x.y.z"` or `version = "next"` in `declare_robusta_lint!`.
    const VERSION: &'static str;

    /// Additional information about the rule.
    ///
    /// Set via `short_description = "..."` in `declare_robusta_lint!`.
    const INFO: RuleInfo;
}

/// Additional information describing a lint rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RuleInfo {
    /// One-sentence, user-facing description of what the rule reports.
    pub short_description: &'static str,
}

/// A file-local lint rule: a `declare_robusta_lint!` declaration for its
/// [`RuleMeta`], and an `impl Rule` with `run`.
pub trait Rule: Sized + Default + fmt::Debug {
    /// Initialize from the rule's settings, or `Value::Null` for the defaults.
    ///
    /// # Errors
    ///
    /// When `value` is not a valid configuration for the rule.
    fn from_configuration(_value: serde_json::Value) -> Result<Self, serde_json::Error> {
        Ok(Self::default())
    }

    /// The settings that differ from the defaults, as the configuration writes them.
    fn to_configuration(&self) -> Option<serde_json::Value> {
        None
    }

    fn run(&self, node: &AstNode<'_>, context: &LintContext<'_, '_>);
}

/// The part of a rule that `cargo lintgen` generates from its `run`.
pub trait RuleRunner: Rule {
    /// `AstType`s that this rule acts on, or `None` if the codegen
    /// can't figure it out and the linter should call `run` on every node.
    const NODE_TYPES: Option<&AstTypesBitset>;

    fn types_info(&self) -> Option<&'static AstTypesBitset> {
        Self::NODE_TYPES
    }
}

/// One enabled rule, configured, and its severity.
#[derive(Clone)]
pub struct RuleConfiguration {
    rule: RuleEnum,
    severity: Severity,
}

impl RuleConfiguration {
    pub const fn new(rule: RuleEnum, severity: Severity) -> Self {
        Self { rule, severity }
    }

    pub const fn rule(&self) -> &RuleEnum {
        &self.rule
    }

    pub const fn severity(&self) -> Severity {
        self.severity
    }

    /// The same configured rule at `severity`.
    #[must_use]
    pub fn with_severity(&self, severity: Severity) -> Self {
        Self { rule: self.rule.clone(), severity }
    }
}

impl fmt::Debug for RuleConfiguration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RuleConfiguration")
            .field("rule_name", &self.rule.name())
            .field("severity", &self.severity)
            .field("settings", &self.rule.to_configuration())
            .finish()
    }
}

impl PartialEq for RuleConfiguration {
    fn eq(&self, other: &Self) -> bool {
        self.rule == other.rule
            && self.severity == other.severity
            && self.rule.to_configuration() == other.rule.to_configuration()
    }
}

impl Eq for RuleConfiguration {}

#[cfg(test)]
mod tests {
    use markdown::{Options, to_html_with_options};
    use robusta_ast::AstType::{self, *};

    use super::{RuleMeta, RuleRunner};
    use crate::rules::{ModifierOrder, UnusedImport, UnusedLocalVariable};

    #[test]
    fn every_registered_rule_has_documentation() {
        let options = Options::gfm();
        for rule in crate::rules::RULES.iter() {
            assert!(
                !rule.documentation().trim().is_empty(),
                "Rule '{}' is missing documentation.",
                rule.name()
            );
            let html = to_html_with_options(rule.documentation(), &options).unwrap();
            assert_ne!(
                html,
                "",
                "Rule '{}' has documentation that renders to nothing.",
                rule.name()
            );
        }
    }

    #[test]
    fn rules_run_on_the_node_kinds_their_code_matches() {
        assert_rule_runs_on_node_types(&UnusedImport, &[ImportDeclaration]);
        assert_rule_runs_on_node_types(&UnusedLocalVariable::default(), &[VariableDeclarator]);
        assert_rule_runs_on_node_types(
            &ModifierOrder,
            &[
                ClassDeclaration,
                InterfaceDeclaration,
                EnumDeclaration,
                EnumConstant,
                RecordDeclaration,
                RecordComponent,
                AnnotationInterfaceDeclaration,
                AnnotationInterfaceElementDeclaration,
                FieldDeclaration,
                MethodDeclaration,
                ConstructorDeclaration,
                CompactConstructorDeclaration,
                FormalParameter,
                CatchParameter,
                LocalVariableDeclaration,
            ],
        );
    }

    fn assert_rule_runs_on_node_types<R: RuleMeta + RuleRunner>(rule: &R, node_types: &[AstType]) {
        let types = rule.types_info().unwrap_or_else(|| panic!("{}: NODE_TYPES is None", R::NAME));
        let actual = types.iter().collect::<Vec<_>>();
        let mut expected = node_types.to_vec();
        expected.sort_unstable_by_key(|ty| *ty as u8);
        assert_eq!(actual, expected, "{}", R::NAME);
    }
}
