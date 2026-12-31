// Auto-generated code, DO NOT EDIT DIRECTLY!
// To regenerate: `cargo lintgen`

#![expect(
    clippy::default_constructed_unit_structs,
    clippy::wrong_self_convention,
    clippy::missing_errors_doc
)]
pub use crate::rules::broken_null_check::BrokenNullCheck;
pub use crate::rules::duplicate_import::DuplicateImport;
pub use crate::rules::modifier_order::ModifierOrder;
pub use crate::rules::prefer_expression_lambda::PreferExpressionLambda;
pub use crate::rules::redundant_lambda_parameter_parentheses::RedundantLambdaParameterParentheses;
pub use crate::rules::redundant_return::RedundantReturn;
pub use crate::rules::redundant_semicolons::RedundantSemicolons;
pub use crate::rules::redundant_super_call::RedundantSuperCall;
pub use crate::rules::unused_import::UnusedImport;
pub use crate::rules::unused_local_variable::UnusedLocalVariable;
pub use crate::rules::uppercase_long_suffix::UppercaseLongSuffix;
use crate::{
    context::LintContext,
    rule::{Rule, RuleCategory, RuleFixMeta, RuleInfo, RuleMeta, RuleRunner},
};
use robusta_semantic::{AstNode, AstTypesBitset};
#[derive(Debug, Clone)]
pub enum RuleEnum {
    BrokenNullCheck(BrokenNullCheck),
    DuplicateImport(DuplicateImport),
    ModifierOrder(ModifierOrder),
    PreferExpressionLambda(PreferExpressionLambda),
    RedundantLambdaParameterParentheses(RedundantLambdaParameterParentheses),
    RedundantReturn(RedundantReturn),
    RedundantSemicolons(RedundantSemicolons),
    RedundantSuperCall(RedundantSuperCall),
    UnusedImport(UnusedImport),
    UnusedLocalVariable(UnusedLocalVariable),
    UppercaseLongSuffix(UppercaseLongSuffix),
}
const BROKEN_NULL_CHECK_ID: usize = 0usize;
const DUPLICATE_IMPORT_ID: usize = 1usize;
const MODIFIER_ORDER_ID: usize = 2usize;
const PREFER_EXPRESSION_LAMBDA_ID: usize = 3usize;
const REDUNDANT_LAMBDA_PARAMETER_PARENTHESES_ID: usize = 4usize;
const REDUNDANT_RETURN_ID: usize = 5usize;
const REDUNDANT_SEMICOLONS_ID: usize = 6usize;
const REDUNDANT_SUPER_CALL_ID: usize = 7usize;
const UNUSED_IMPORT_ID: usize = 8usize;
const UNUSED_LOCAL_VARIABLE_ID: usize = 9usize;
const UPPERCASE_LONG_SUFFIX_ID: usize = 10usize;
static RULE_NAMES: [&str; 11usize] = [
    BrokenNullCheck::NAME,
    DuplicateImport::NAME,
    ModifierOrder::NAME,
    PreferExpressionLambda::NAME,
    RedundantLambdaParameterParentheses::NAME,
    RedundantReturn::NAME,
    RedundantSemicolons::NAME,
    RedundantSuperCall::NAME,
    UnusedImport::NAME,
    UnusedLocalVariable::NAME,
    UppercaseLongSuffix::NAME,
];
impl RuleEnum {
    pub fn id(&self) -> usize {
        match self {
            Self::BrokenNullCheck(_) => BROKEN_NULL_CHECK_ID,
            Self::DuplicateImport(_) => DUPLICATE_IMPORT_ID,
            Self::ModifierOrder(_) => MODIFIER_ORDER_ID,
            Self::PreferExpressionLambda(_) => PREFER_EXPRESSION_LAMBDA_ID,
            Self::RedundantLambdaParameterParentheses(_) => {
                REDUNDANT_LAMBDA_PARAMETER_PARENTHESES_ID
            }
            Self::RedundantReturn(_) => REDUNDANT_RETURN_ID,
            Self::RedundantSemicolons(_) => REDUNDANT_SEMICOLONS_ID,
            Self::RedundantSuperCall(_) => REDUNDANT_SUPER_CALL_ID,
            Self::UnusedImport(_) => UNUSED_IMPORT_ID,
            Self::UnusedLocalVariable(_) => UNUSED_LOCAL_VARIABLE_ID,
            Self::UppercaseLongSuffix(_) => UPPERCASE_LONG_SUFFIX_ID,
        }
    }
    pub fn name(&self) -> &'static str {
        RULE_NAMES[self.id()]
    }
    pub fn category(&self) -> RuleCategory {
        match self {
            Self::BrokenNullCheck(_) => BrokenNullCheck::CATEGORY,
            Self::DuplicateImport(_) => DuplicateImport::CATEGORY,
            Self::ModifierOrder(_) => ModifierOrder::CATEGORY,
            Self::PreferExpressionLambda(_) => PreferExpressionLambda::CATEGORY,
            Self::RedundantLambdaParameterParentheses(_) => {
                RedundantLambdaParameterParentheses::CATEGORY
            }
            Self::RedundantReturn(_) => RedundantReturn::CATEGORY,
            Self::RedundantSemicolons(_) => RedundantSemicolons::CATEGORY,
            Self::RedundantSuperCall(_) => RedundantSuperCall::CATEGORY,
            Self::UnusedImport(_) => UnusedImport::CATEGORY,
            Self::UnusedLocalVariable(_) => UnusedLocalVariable::CATEGORY,
            Self::UppercaseLongSuffix(_) => UppercaseLongSuffix::CATEGORY,
        }
    }
    #[doc = r" This [`Rule`]'s auto-fix capabilities."]
    pub fn fix(&self) -> RuleFixMeta {
        match self {
            Self::BrokenNullCheck(_) => BrokenNullCheck::FIX,
            Self::DuplicateImport(_) => DuplicateImport::FIX,
            Self::ModifierOrder(_) => ModifierOrder::FIX,
            Self::PreferExpressionLambda(_) => PreferExpressionLambda::FIX,
            Self::RedundantLambdaParameterParentheses(_) => {
                RedundantLambdaParameterParentheses::FIX
            }
            Self::RedundantReturn(_) => RedundantReturn::FIX,
            Self::RedundantSemicolons(_) => RedundantSemicolons::FIX,
            Self::RedundantSuperCall(_) => RedundantSuperCall::FIX,
            Self::UnusedImport(_) => UnusedImport::FIX,
            Self::UnusedLocalVariable(_) => UnusedLocalVariable::FIX,
            Self::UppercaseLongSuffix(_) => UppercaseLongSuffix::FIX,
        }
    }
    #[doc = r" Whether this rule takes settings."]
    pub fn has_config(&self) -> bool {
        match self {
            Self::BrokenNullCheck(_) => BrokenNullCheck::HAS_CONFIG,
            Self::DuplicateImport(_) => DuplicateImport::HAS_CONFIG,
            Self::ModifierOrder(_) => ModifierOrder::HAS_CONFIG,
            Self::PreferExpressionLambda(_) => PreferExpressionLambda::HAS_CONFIG,
            Self::RedundantLambdaParameterParentheses(_) => {
                RedundantLambdaParameterParentheses::HAS_CONFIG
            }
            Self::RedundantReturn(_) => RedundantReturn::HAS_CONFIG,
            Self::RedundantSemicolons(_) => RedundantSemicolons::HAS_CONFIG,
            Self::RedundantSuperCall(_) => RedundantSuperCall::HAS_CONFIG,
            Self::UnusedImport(_) => UnusedImport::HAS_CONFIG,
            Self::UnusedLocalVariable(_) => UnusedLocalVariable::HAS_CONFIG,
            Self::UppercaseLongSuffix(_) => UppercaseLongSuffix::HAS_CONFIG,
        }
    }
    pub fn documentation(&self) -> &'static str {
        match self {
            Self::BrokenNullCheck(_) => BrokenNullCheck::documentation(),
            Self::DuplicateImport(_) => DuplicateImport::documentation(),
            Self::ModifierOrder(_) => ModifierOrder::documentation(),
            Self::PreferExpressionLambda(_) => PreferExpressionLambda::documentation(),
            Self::RedundantLambdaParameterParentheses(_) => {
                RedundantLambdaParameterParentheses::documentation()
            }
            Self::RedundantReturn(_) => RedundantReturn::documentation(),
            Self::RedundantSemicolons(_) => RedundantSemicolons::documentation(),
            Self::RedundantSuperCall(_) => RedundantSuperCall::documentation(),
            Self::UnusedImport(_) => UnusedImport::documentation(),
            Self::UnusedLocalVariable(_) => UnusedLocalVariable::documentation(),
            Self::UppercaseLongSuffix(_) => UppercaseLongSuffix::documentation(),
        }
    }
    pub fn schema(
        &self,
        generator: &mut schemars::SchemaGenerator,
    ) -> Option<schemars::schema::Schema> {
        match self {
            Self::BrokenNullCheck(_) => BrokenNullCheck::config_schema(generator),
            Self::DuplicateImport(_) => DuplicateImport::config_schema(generator),
            Self::ModifierOrder(_) => ModifierOrder::config_schema(generator),
            Self::PreferExpressionLambda(_) => PreferExpressionLambda::config_schema(generator),
            Self::RedundantLambdaParameterParentheses(_) => {
                RedundantLambdaParameterParentheses::config_schema(generator)
            }
            Self::RedundantReturn(_) => RedundantReturn::config_schema(generator),
            Self::RedundantSemicolons(_) => RedundantSemicolons::config_schema(generator),
            Self::RedundantSuperCall(_) => RedundantSuperCall::config_schema(generator),
            Self::UnusedImport(_) => UnusedImport::config_schema(generator),
            Self::UnusedLocalVariable(_) => UnusedLocalVariable::config_schema(generator),
            Self::UppercaseLongSuffix(_) => UppercaseLongSuffix::config_schema(generator),
        }
    }
    #[doc = r" The version of Robusta in which this rule was first available."]
    pub fn version(&self) -> &'static str {
        match self {
            Self::BrokenNullCheck(_) => BrokenNullCheck::VERSION,
            Self::DuplicateImport(_) => DuplicateImport::VERSION,
            Self::ModifierOrder(_) => ModifierOrder::VERSION,
            Self::PreferExpressionLambda(_) => PreferExpressionLambda::VERSION,
            Self::RedundantLambdaParameterParentheses(_) => {
                RedundantLambdaParameterParentheses::VERSION
            }
            Self::RedundantReturn(_) => RedundantReturn::VERSION,
            Self::RedundantSemicolons(_) => RedundantSemicolons::VERSION,
            Self::RedundantSuperCall(_) => RedundantSuperCall::VERSION,
            Self::UnusedImport(_) => UnusedImport::VERSION,
            Self::UnusedLocalVariable(_) => UnusedLocalVariable::VERSION,
            Self::UppercaseLongSuffix(_) => UppercaseLongSuffix::VERSION,
        }
    }
    #[doc = r" Additional information about this rule."]
    pub fn info(&self) -> RuleInfo {
        match self {
            Self::BrokenNullCheck(_) => BrokenNullCheck::INFO,
            Self::DuplicateImport(_) => DuplicateImport::INFO,
            Self::ModifierOrder(_) => ModifierOrder::INFO,
            Self::PreferExpressionLambda(_) => PreferExpressionLambda::INFO,
            Self::RedundantLambdaParameterParentheses(_) => {
                RedundantLambdaParameterParentheses::INFO
            }
            Self::RedundantReturn(_) => RedundantReturn::INFO,
            Self::RedundantSemicolons(_) => RedundantSemicolons::INFO,
            Self::RedundantSuperCall(_) => RedundantSuperCall::INFO,
            Self::UnusedImport(_) => UnusedImport::INFO,
            Self::UnusedLocalVariable(_) => UnusedLocalVariable::INFO,
            Self::UppercaseLongSuffix(_) => UppercaseLongSuffix::INFO,
        }
    }
    #[doc = r" One-sentence, user-facing description of what this rule reports."]
    pub fn short_description(&self) -> &'static str {
        self.info().short_description
    }
    pub fn from_configuration(&self, value: serde_json::Value) -> Result<Self, serde_json::Error> {
        match self {
            Self::BrokenNullCheck(_) => {
                Ok(Self::BrokenNullCheck(BrokenNullCheck::from_configuration(value)?))
            }
            Self::DuplicateImport(_) => {
                Ok(Self::DuplicateImport(DuplicateImport::from_configuration(value)?))
            }
            Self::ModifierOrder(_) => {
                Ok(Self::ModifierOrder(ModifierOrder::from_configuration(value)?))
            }
            Self::PreferExpressionLambda(_) => {
                Ok(Self::PreferExpressionLambda(PreferExpressionLambda::from_configuration(value)?))
            }
            Self::RedundantLambdaParameterParentheses(_) => {
                Ok(Self::RedundantLambdaParameterParentheses(
                    RedundantLambdaParameterParentheses::from_configuration(value)?,
                ))
            }
            Self::RedundantReturn(_) => {
                Ok(Self::RedundantReturn(RedundantReturn::from_configuration(value)?))
            }
            Self::RedundantSemicolons(_) => {
                Ok(Self::RedundantSemicolons(RedundantSemicolons::from_configuration(value)?))
            }
            Self::RedundantSuperCall(_) => {
                Ok(Self::RedundantSuperCall(RedundantSuperCall::from_configuration(value)?))
            }
            Self::UnusedImport(_) => {
                Ok(Self::UnusedImport(UnusedImport::from_configuration(value)?))
            }
            Self::UnusedLocalVariable(_) => {
                Ok(Self::UnusedLocalVariable(UnusedLocalVariable::from_configuration(value)?))
            }
            Self::UppercaseLongSuffix(_) => {
                Ok(Self::UppercaseLongSuffix(UppercaseLongSuffix::from_configuration(value)?))
            }
        }
    }
    pub fn to_configuration(&self) -> Option<serde_json::Value> {
        match self {
            Self::BrokenNullCheck(rule) => rule.to_configuration(),
            Self::DuplicateImport(rule) => rule.to_configuration(),
            Self::ModifierOrder(rule) => rule.to_configuration(),
            Self::PreferExpressionLambda(rule) => rule.to_configuration(),
            Self::RedundantLambdaParameterParentheses(rule) => rule.to_configuration(),
            Self::RedundantReturn(rule) => rule.to_configuration(),
            Self::RedundantSemicolons(rule) => rule.to_configuration(),
            Self::RedundantSuperCall(rule) => rule.to_configuration(),
            Self::UnusedImport(rule) => rule.to_configuration(),
            Self::UnusedLocalVariable(rule) => rule.to_configuration(),
            Self::UppercaseLongSuffix(rule) => rule.to_configuration(),
        }
    }
    #[inline(never)]
    pub(crate) fn run(&self, node: &AstNode<'_>, context: &LintContext<'_, '_>) {
        match self {
            Self::BrokenNullCheck(rule) => rule.run(node, context),
            Self::DuplicateImport(rule) => rule.run(node, context),
            Self::ModifierOrder(rule) => rule.run(node, context),
            Self::PreferExpressionLambda(rule) => rule.run(node, context),
            Self::RedundantLambdaParameterParentheses(rule) => rule.run(node, context),
            Self::RedundantReturn(rule) => rule.run(node, context),
            Self::RedundantSemicolons(rule) => rule.run(node, context),
            Self::RedundantSuperCall(rule) => rule.run(node, context),
            Self::UnusedImport(rule) => rule.run(node, context),
            Self::UnusedLocalVariable(rule) => rule.run(node, context),
            Self::UppercaseLongSuffix(rule) => rule.run(node, context),
        }
    }
    pub fn types_info(&self) -> Option<&'static AstTypesBitset> {
        match self {
            Self::BrokenNullCheck(rule) => rule.types_info(),
            Self::DuplicateImport(rule) => rule.types_info(),
            Self::ModifierOrder(rule) => rule.types_info(),
            Self::PreferExpressionLambda(rule) => rule.types_info(),
            Self::RedundantLambdaParameterParentheses(rule) => rule.types_info(),
            Self::RedundantReturn(rule) => rule.types_info(),
            Self::RedundantSemicolons(rule) => rule.types_info(),
            Self::RedundantSuperCall(rule) => rule.types_info(),
            Self::UnusedImport(rule) => rule.types_info(),
            Self::UnusedLocalVariable(rule) => rule.types_info(),
            Self::UppercaseLongSuffix(rule) => rule.types_info(),
        }
    }
}
impl PartialEq for RuleEnum {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}
impl Eq for RuleEnum {}
pub static RULES: std::sync::LazyLock<Vec<RuleEnum>> = std::sync::LazyLock::new(|| {
    vec![
        RuleEnum::BrokenNullCheck(BrokenNullCheck::default()),
        RuleEnum::DuplicateImport(DuplicateImport::default()),
        RuleEnum::ModifierOrder(ModifierOrder::default()),
        RuleEnum::PreferExpressionLambda(PreferExpressionLambda::default()),
        RuleEnum::RedundantLambdaParameterParentheses(
            RedundantLambdaParameterParentheses::default(),
        ),
        RuleEnum::RedundantReturn(RedundantReturn::default()),
        RuleEnum::RedundantSemicolons(RedundantSemicolons::default()),
        RuleEnum::RedundantSuperCall(RedundantSuperCall::default()),
        RuleEnum::UnusedImport(UnusedImport::default()),
        RuleEnum::UnusedLocalVariable(UnusedLocalVariable::default()),
        RuleEnum::UppercaseLongSuffix(UppercaseLongSuffix::default()),
    ]
});
