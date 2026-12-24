// Directory adapted from https://github.com/oxc-project/oxc/tree/9c2aca202632ade8ef1a20031aa9a011170a3651/tasks/linter_codegen/src

#![allow(clippy::print_stdout)]

use std::{fmt::Write as _, fs, io, path::Path};

use robusta_tasks_common::{project_root, rust_fmt};
use syn::File;

use crate::{
    early_diverge_detector::EarlyDivergeDetector,
    if_else_detector::IfElseKindDetector,
    let_else_detector::LetElseDetector,
    match_detector::MatchDetector,
    node_type_set::NodeTypeSet,
    rules::{RuleEntry, find_rule_source_file, get_all_rules},
    utils::{find_impl_function, find_rule_impl_block},
};

mod early_diverge_detector;
mod if_else_detector;
mod let_else_detector;
mod match_detector;
mod node_type_set;
mod rules;
mod rules_enum;
mod utils;

fn main() -> io::Result<()> {
    let root = project_root();
    let rules_file_contents = fs::read_to_string(root.join("crates/robusta_linter/src/rules.rs"))?;
    let rule_entries = get_all_rules(&rules_file_contents);

    generate_rule_runner_impls(&root, &rule_entries)?;
    generate_rules_enum_file(&root, &rule_entries)
}

/// Generate the `rule_runner_impls.rs` file that names the node kinds each rule runs on.
fn generate_rule_runner_impls(root: &Path, rule_entries: &[RuleEntry<'_>]) -> io::Result<()> {
    let mut out = String::new();
    out.push_str("// Auto-generated code, DO NOT EDIT DIRECTLY!\n");
    out.push_str("// To regenerate: `cargo lintgen`\n\n");
    out.push_str("use robusta_ast::AstType;\n");
    out.push_str("use robusta_semantic::AstTypesBitset;\n\n");
    out.push_str("use crate::rule::RuleRunner;\n\n");

    for rule in rule_entries {
        // Try to open the rule source file and use syn to detect node types
        let mut detected_types = None;
        if let Some(src_path) = find_rule_source_file(root, rule)
            && let Ok(src_contents) = fs::read_to_string(&src_path)
            && let Ok(file) = syn::parse_file(&src_contents)
        {
            detected_types = detect_top_level_node_types(&file, rule);
        }

        let node_types_init = detected_types.map_or_else(
            || "None".to_string(),
            |types| format!("Some(&{})", types.to_ast_type_bitset_string()),
        );

        write!(
            out,
            r"
impl RuleRunner for crate::rules::{rule_module}::{rule_struct} {{
    const NODE_TYPES: Option<&AstTypesBitset> = {node_types_init};
}}
            ",
            rule_module = rule.rule_module_name,
            rule_struct = rule.rule_struct_name(),
        )
        .unwrap();
    }

    write_generated(root, "rule_runner_impls.rs", &out)?;
    println!("Generated {} impls into rule_runner_impls.rs", rule_entries.len());
    Ok(())
}

/// Generate the `rules_enum.rs` file that holds the rule registry.
fn generate_rules_enum_file(root: &Path, rule_entries: &[RuleEntry<'_>]) -> io::Result<()> {
    write_generated(root, "rules_enum.rs", &rules_enum::generate_rules_enum(rule_entries))?;
    println!("Generated RuleEnum with {} variants into rules_enum.rs", rule_entries.len());
    Ok(())
}

/// Format `code` and write it to the linter's generated `file_name`, if that changes the file.
fn write_generated(root: &Path, file_name: &str, code: &str) -> io::Result<()> {
    let formatted_out = rust_fmt(code)?;
    let target_path = root.join("crates/robusta_linter/src/generated").join(file_name);
    if !fs::read(&target_path).is_ok_and(|existing| existing == formatted_out.as_bytes()) {
        fs::write(&target_path, formatted_out)?;
    }
    Ok(())
}

/// Detect the top-level node types used in a lint rule file by analyzing the Rust AST with `syn`.
/// Returns `Some(bitset)` if at least one node type can be determined, otherwise `None`.
fn detect_top_level_node_types(file: &File, rule: &RuleEntry) -> Option<NodeTypeSet> {
    let rule_impl = find_rule_impl_block(file, &rule.rule_struct_name())?;
    let run_func = find_impl_function(rule_impl, "run")?;

    LetElseDetector::from_run_func(run_func)
        .or_else(|| MatchDetector::from_run_func(run_func))
        .or_else(|| IfElseKindDetector::from_run_func(run_func))
        .or_else(|| EarlyDivergeDetector::from_run_func(run_func))
}

/// Result of attempting to collect node type variants.
#[derive(Debug, PartialEq, Eq)]
enum CollectionResult {
    /// All syntax recognized as supported, variants collected should be complete.
    Complete,
    /// Some syntax not recognized as supported, variants collected may be incomplete
    /// and should not be treated as valid. We should default to running on any node type.
    Incomplete,
}
