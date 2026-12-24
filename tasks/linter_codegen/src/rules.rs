use std::path::{Path, PathBuf};

use convert_case::{Case, Casing};

/// A lint rule, as its `mod` statement in `rules.rs` names it.
pub struct RuleEntry<'e> {
    /// The rule's module name, like `unused_import` in `unused_import::UnusedImport`.
    pub rule_module_name: &'e str,
}

impl RuleEntry<'_> {
    /// Get the rule's struct name, like `UnusedImport` in `unused_import::UnusedImport`.
    pub fn rule_struct_name(&self) -> String {
        self.rule_module_name.to_case(Case::Pascal)
    }
}

/// Parses `crates/robusta_linter/src/rules.rs` to extract all lint rule declarations into a list
/// of `RuleEntry` by scanning the module declarations.
pub fn get_all_rules(contents: &str) -> Vec<RuleEntry<'_>> {
    // Preserve declaration order - do not sort
    contents
        .lines()
        .filter_map(|line| line.strip_circumfix("pub(crate) mod ", ';'))
        .map(|rule_module_name| RuleEntry { rule_module_name })
        .collect()
}

/// Given a rule entry, attempt to find its corresponding source file path
pub fn find_rule_source_file(root: &Path, rule: &RuleEntry) -> Option<PathBuf> {
    // A rule path corresponds to:
    // 1) `crates/robusta_linter/src/rules/<rule>.rs`
    // 2) `crates/robusta_linter/src/rules/<rule>/mod.rs`
    let rules_path = root.join("crates/robusta_linter/src/rules");

    let direct_path = rules_path.join(format!("{}.rs", rule.rule_module_name));
    if direct_path.exists() {
        return Some(direct_path);
    }

    let mod_path = rules_path.join(rule.rule_module_name).join("mod.rs");
    if mod_path.exists() {
        return Some(mod_path);
    }

    None
}
