// Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/apps/oxlint/src/mode/rules.rs
use std::path::Path;

use robusta_linter::LintFilter;

use crate::command::ConfigOptions;
use crate::core::config::{SelectionFeatures, resolve_config};
use crate::output::Output;
use crate::output_formatter::OutputFormatter;
use crate::result::CliRunResult;
use crate::utils::working_directory;

pub fn run_rules(
    out: &mut Output,
    options: &ConfigOptions,
    filters: &[LintFilter],
    output_formatter: &OutputFormatter,
) -> CliRunResult {
    let config = match working_directory()
        .and_then(|cwd| resolve_config(&cwd, options.config.as_deref(), SelectionFeatures::LINT))
    {
        Ok(config) => config,
        Err(message) => {
            out.stderr_line(&message);
            return CliRunResult::ConfigResolutionFailed;
        }
    };
    let config = config.lint.with_filters(filters).build(Path::new(""));
    let enabled = config.rules().iter().map(|rule| rule.rule().name()).collect();
    if let Some(output) = output_formatter.all_rules(&enabled) {
        out.stdout(&output);
    }
    CliRunResult::RulesListed
}
