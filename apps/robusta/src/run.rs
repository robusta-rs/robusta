use crate::command::{self, Command};
use crate::lint::{CliRunner, Execution, SourceCommand, format_execution, rule_execution};
use crate::lsp;
use crate::mode;
use crate::output::Output;
use crate::result::CliRunResult;

/// Execute a parsed command against the process-owned output.
pub fn run(command: Command, out: &mut Output) -> CliRunResult {
    let source_command = match command {
        Command::Check(command::CheckCommand {
            config_options,
            ignore_options,
            filter_options,
            fix_options,
            preview,
            prune_suppressions,
            report_unused_suppressions,
            source_options,
        }) => {
            let suppression_options =
                command::SuppressionOptions { suppress_all: false, prune_suppressions };
            let input = &source_options.input;
            rule_execution(out, fix_options, preview, suppression_options, input).map(
                |(fix, baseline)| SourceCommand {
                    config_options,
                    ignore_options,
                    filters: filter_options.filters,
                    execution: Execution::Check(fix, baseline),
                    list_rules: false,
                    report_unused_suppressions,
                    source_options,
                },
            )
        }
        Command::Format(command::FormatCommand {
            config_options,
            ignore_options,
            fix,
            preview,
            source_options,
        }) => format_execution(out, fix, preview).map(|execution| SourceCommand {
            config_options,
            ignore_options,
            // `format` runs no rules, so it has no filter or audit surface.
            filters: Vec::new(),
            execution: Execution::Format(execution),
            list_rules: false,
            report_unused_suppressions: command::ReportUnusedSuppressions::Configured,
            source_options,
        }),
        Command::Lint(command::LintCommand {
            list_rules,
            config_options,
            ignore_options,
            filter_options,
            fix_options,
            preview,
            suppression_options,
            report_unused_suppressions,
            source_options,
        }) => {
            let input = &source_options.input;
            rule_execution(out, fix_options, preview, suppression_options, input).map(
                |(fix, baseline)| SourceCommand {
                    config_options,
                    ignore_options,
                    filters: filter_options.filters,
                    execution: Execution::Lint(fix, baseline),
                    list_rules,
                    report_unused_suppressions,
                    source_options,
                },
            )
        }
        Command::Init(_) => return mode::run_init(out),
        Command::Config(command::ConfigCommand { files: None, config_options, .. }) => {
            return mode::run_print_config(out, &config_options);
        }
        Command::Config(command::ConfigCommand {
            files: Some(listing), config_options, ..
        }) => {
            return mode::run_debug_files(out, &listing, &config_options);
        }
        Command::Lsp(command::LspCommand) => return lsp::run_lsp(),
    };
    match source_command {
        Ok(source_command) => CliRunner::new(source_command).run(out),
        Err(result) => result,
    }
}
