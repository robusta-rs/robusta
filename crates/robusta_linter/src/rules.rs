// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_linter/src/rules.rs

//! All built-in lint rules.
//!
//! New rules need to be added to these `mod` statements.
//! Then run `cargo lintgen` to regenerate the `RuleEnum` and the `RuleRunner` impls.

pub(crate) mod broken_null_check;
pub(crate) mod duplicate_import;
pub(crate) mod modifier_order;
pub(crate) mod prefer_expression_lambda;
pub(crate) mod redundant_lambda_parameter_parentheses;
pub(crate) mod redundant_return;
pub(crate) mod redundant_semicolons;
pub(crate) mod redundant_super_call;
pub(crate) mod unused_import;
pub(crate) mod unused_local_variable;
pub(crate) mod uppercase_long_suffix;

// Re-export RuleEnum, RULES, and all rule types from generated code
pub use crate::generated::rules_enum::*;

/// The built-in rule named `name`.
pub fn find_builtin_rule(name: &str) -> Option<&'static RuleEnum> {
    RULES.iter().find(|rule| rule.name() == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `RuleCategory::ALL` is the vocabulary a frontend offers for category
    /// selection, so a category a rule declares but the list omits would be a
    /// group no user could name. This is the guard that the list stays honest.
    #[test]
    fn every_declared_category_is_listed_and_addressable_by_name() {
        for rule in RULES.iter() {
            let category = rule.category();
            assert!(
                crate::RuleCategory::ALL.contains(&category),
                "{} declares a category missing from RuleCategory::ALL",
                rule.name()
            );
        }
        for category in crate::RuleCategory::ALL {
            assert_eq!(crate::RuleCategory::from_name(category.as_str()), Some(category));
        }
        assert_eq!(crate::RuleCategory::from_name("all"), None);
        assert_eq!(crate::RuleCategory::from_name(""), None);
    }
}
