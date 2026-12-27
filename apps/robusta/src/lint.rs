use std::fmt::Write as _;
use std::io;
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::time::Instant;
use std::vec;

use robusta_allocator::{Allocator, AllocatorPool};
use robusta_diagnostics::{DiagnosticService, FileReport, reporter::DiagnosticResult};
use robusta_linter::{FixKind, Linter, RuleTimingStore};
use robusta_parser::Source;

use crate::baseline::{self, Baseline};
use crate::core::config::SelectionFeatures;
use crate::output::Output;
use crate::output_formatter::{ExecutionSummary, OutputFormat, OutputFormatter, ReportStream};
use crate::result::CliRunResult;
use crate::run::FormatExecution;
use crate::service::{Fault, FileOutcome, FileRun, process_one, source_text};
use crate::walk::{SelectedFile, selected_files};
use crate::{command, mode, output_formatter, parallel, walk};

/// What a run does with source and the baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Execution {
    Check(FixExecution, baseline::Mode),
    Format(FormatExecution),
    Lint(FixExecution, baseline::Mode),
}

impl Execution {
    const fn selection_features(self) -> SelectionFeatures {
        match self {
            Self::Check(..) => SelectionFeatures::CHECK,
            Self::Format(_) => SelectionFeatures::FORMAT,
            Self::Lint(..) => SelectionFeatures::LINT,
        }
    }

    pub const fn is_write(self) -> bool {
        matches!(
            self,
            Self::Check(FixExecution::Write { .. }, _)
                | Self::Format(FormatExecution::Write)
                | Self::Lint(FixExecution::Write { .. }, _)
        )
    }

    pub const fn preview_output(self) -> Option<PreviewOutput> {
        match self {
            Self::Check(FixExecution::Preview { output, .. }, _)
            | Self::Format(FormatExecution::Preview(output))
            | Self::Lint(FixExecution::Preview { output, .. }, _) => Some(output),
            Self::Check(FixExecution::Verify | FixExecution::Write { .. }, _)
            | Self::Format(FormatExecution::Verify | FormatExecution::Write)
            | Self::Lint(FixExecution::Verify | FixExecution::Write { .. }, _) => None,
        }
    }

    /// The baseline mode, for a run that lints.
    const fn baseline(self) -> Option<baseline::Mode> {
        match self {
            Self::Check(_, mode) | Self::Lint(_, mode) => Some(mode),
            Self::Format(_) => None,
        }
    }
}

/// What `check` and `lint` do with source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixExecution {
    Verify,
    Preview { output: PreviewOutput, fix_kind: FixKind },
    Write { fix_kind: FixKind },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewOutput {
    Diff,
    ListDifferent,
}

impl PreviewOutput {
    pub(super) const fn from_change_output(output: command::ChangeOutput) -> Option<Self> {
        match output {
            command::ChangeOutput::Default => None,
            command::ChangeOutput::Diff => Some(Self::Diff),
            command::ChangeOutput::ListDifferent => Some(Self::ListDifferent),
        }
    }

    const fn flag(self) -> &'static str {
        match self {
            Self::Diff => "--diff",
            Self::ListDifferent => "--list-different",
        }
    }
}

/// Resolve the fix, preview, and baseline flags of `check` and `lint`.
pub fn rule_execution(
    out: &mut Output,
    fix_options: command::FixOptions,
    output: command::ChangeOutput,
    suppress_all: bool,
    prune_suppressions: bool,
) -> Result<(FixExecution, baseline::Mode), CliRunResult> {
    let preview = PreviewOutput::from_change_output(output);
    let fix_kind = fix_options.fix_kind();
    let fix = match preview {
        Some(output) if fix_options.fix => {
            return Err(redundant_safe_preview(out, output));
        }
        Some(output) => FixExecution::Preview { output, fix_kind },
        None if fix_options.fix => FixExecution::Write { fix_kind },
        None if fix_options.unsafe_fixes => {
            out.stderr_line(
                "Error: `--unsafe-fixes` requires `--fix`, `--diff`, or `--list-different`",
            );
            return Err(CliRunResult::InvalidOptionUnsafeFixesWithoutFix);
        }
        None => FixExecution::Verify,
    };
    let (mode, flag) = match (suppress_all, prune_suppressions) {
        (false, false) => return Ok((fix, baseline::Mode::Enforce)),
        (true, true) => {
            out.stderr_line(
                "Error: `--suppress-all` cannot be combined with `--prune-suppressions`",
            );
            return Err(CliRunResult::InvalidOptionSuppressAllWithPrune);
        }
        (true, false) => (baseline::Mode::SuppressAll, "--suppress-all"),
        (false, true) => (baseline::Mode::Prune, "--prune-suppressions"),
    };
    // A preview promises to write nothing, and both flags write the baseline.
    if let Some(output) = preview {
        let output_flag = output.flag();
        out.stderr_line(&format!("Error: `{flag}` cannot be combined with `{output_flag}`"));
        return Err(CliRunResult::InvalidOptionBaselineUpdateWithPreview);
    }
    Ok((fix, mode))
}

pub fn redundant_safe_preview(out: &mut Output, output: PreviewOutput) -> CliRunResult {
    let output_flag = output.flag();
    out.stderr_line(&format!("Error: `--fix` cannot be used at the same time as `{output_flag}`"));
    CliRunResult::InvalidOptionFixWithPreview
}

/// The first option that cannot be combined with `--stdin-filepath`. A stdin run has
/// no file tree to select from, writes no files, and already uses stdout for its result.
fn stdin_conflict(
    input: &command::Input,
    ignore_options: &command::IgnoreOptions,
    runtime_options: &command::RuntimeOptions,
    execution: Execution,
) -> Option<String> {
    if let Some(path) = input.paths.first() {
        return Some(path.display().to_string());
    }
    let flag = if !ignore_options.ignore_path.is_empty() {
        "--ignore-path"
    } else if !ignore_options.ignore_pattern.is_empty() {
        "--ignore-pattern"
    } else if runtime_options.threads.is_some() {
        "--threads"
    } else if let Some(output) = execution.preview_output() {
        output.flag()
    } else {
        match execution.baseline() {
            Some(baseline::Mode::SuppressAll) => "--suppress-all",
            Some(baseline::Mode::Prune) => "--prune-suppressions",
            Some(baseline::Mode::Enforce) | None => return None,
        }
    };
    Some(flag.to_owned())
}

/// The outcome of completed totals, whose failures all exit with `1`.
fn finish_diagnostics(
    result: &DiagnosticResult,
    options: &command::WarningOptions,
) -> CliRunResult {
    if result.max_warnings_exceeded() {
        CliRunResult::MaxWarningsExceeded
    } else if result.errors_count() > 0 {
        CliRunResult::FindingsReported
    } else if options.deny_warnings && result.warnings_count() > 0 {
        CliRunResult::WarningsDenied
    } else {
        CliRunResult::RunSucceeded
    }
}

/// The run's diagnostics and totals as file outcomes arrive.
struct RunReport {
    service: DiagnosticService,
    report_stream: ReportStream,
    reporter: OutputFormat,
    silent: bool,
    /// Whether the run updates the baseline once every file is processed.
    updates_baseline: bool,
    fault: Option<Fault>,
    baseline_records: Vec<baseline::FileRecord>,
    /// The deleted files the baseline still names, in path order, until a file
    /// after them is absorbed.
    deleted: Peekable<vec::IntoIter<(PathBuf, baseline::FileRecord)>>,
    /// The outcomes from the first obsolete allowance on, until the run knows
    /// whether to report it.
    held: Vec<FileOutcome>,
}

impl RunReport {
    /// Whether the run updates the baseline instead of reporting its obsolete
    /// allowances, unless a later file fails.
    const fn will_update_baseline(&self) -> bool {
        self.updates_baseline && self.fault.is_none()
    }

    /// Take the outcome of one file, after those of the deleted files before
    /// it.
    fn absorb(&mut self, out: &mut Output, file: &SelectedFile, outcome: FileOutcome) {
        self.absorb_deleted(out, Some(&file.path));
        self.absorb_outcome(out, outcome);
    }

    /// Take the outcomes of the deleted files before `path`, or of all that
    /// remain.
    fn absorb_deleted(&mut self, out: &mut Output, path: Option<&Path>) {
        while let Some((_, record)) =
            self.deleted.next_if(|(deleted, _)| path.is_none_or(|path| deleted.as_path() < path))
        {
            let outcome = FileOutcome {
                output: String::new(),
                report: None,
                fault: None,
                baseline: Some(record),
            };
            self.absorb_outcome(out, outcome);
        }
    }

    /// Write one outcome, or hold it from the first obsolete allowance on while
    /// a later file decides whether that allowance is reported.
    fn absorb_outcome(&mut self, out: &mut Output, outcome: FileOutcome) {
        if let Some(file_fault) = outcome.fault {
            self.fault = Some(self.fault.map_or(file_fault, |first| first.merge(file_fault)));
        }
        if self.will_update_baseline()
            && (!self.held.is_empty()
                || outcome.baseline.as_ref().is_some_and(baseline::FileRecord::is_obsolete))
        {
            self.held.push(outcome);
            return;
        }
        self.write_held(out);
        self.write(out, outcome);
    }

    fn write_held(&mut self, out: &mut Output) {
        for outcome in std::mem::take(&mut self.held) {
            self.write(out, outcome);
        }
    }

    /// Write one file's output and its rendered diagnostics.
    fn write(&mut self, out: &mut Output, outcome: FileOutcome) {
        let FileOutcome { output, mut report, baseline, .. } = outcome;
        if let Some(record) = &baseline
            && record.is_obsolete()
            && !self.will_update_baseline()
        {
            report
                .get_or_insert_with(|| FileReport::new(Vec::new()))
                .add_diagnostics(record.diagnostics(self.reporter));
        }
        // A failure goes to standard error: rendered there by the default
        // reporter, and as a line beside any other report on standard output.
        let failure = report.as_ref().filter(|report| report.is_failure());
        let stream = match failure {
            Some(_) if self.reporter == OutputFormat::Default => ReportStream::Stderr,
            _ => self.report_stream,
        };
        let mut failure_lines = String::new();
        if let Some(failure) = failure
            && stream == ReportStream::Stdout
            && !self.silent
        {
            for error in failure.diagnostics() {
                writeln!(failure_lines, "Error: {error}").expect("writing to a String");
            }
        }
        let rendered = report.and_then(|report| self.service.report(report));
        let rendered = rendered.as_deref().unwrap_or_default();
        match stream {
            ReportStream::Stdout => {
                debug_assert!(output.is_empty(), "standard output carries the report");
                out.report(rendered, &failure_lines);
            }
            ReportStream::Stderr => out.report(&output, rendered),
        }
        self.baseline_records.extend(baseline);
    }

    /// Write what the report still holds and, after a complete run, write the updated baseline.
    fn settle_baseline(&mut self, out: &mut Output, baseline: &Baseline) {
        self.absorb_deleted(out, None);
        self.write_held(out);
        let complete = self.fault.is_none();
        let settlement = baseline.settle(std::mem::take(&mut self.baseline_records), complete);
        if settlement.exceeded > 0 && !self.silent {
            let (allowances, their) = if settlement.exceeded == 1 {
                ("allowance", "its")
            } else {
                ("allowances", "their")
            };
            out.stderr_line(&format!(
                "{}: {} {allowances} exceeded, so all of {their} findings are reported",
                baseline::FILE_NAME,
                settlement.exceeded
            ));
        }
        if let Some(allowances) = settlement.update {
            match baseline.write(&allowances) {
                Ok(action) if !self.silent => {
                    out.stderr_line(&format!("{}: {action}", baseline::FILE_NAME));
                }
                Ok(_) => {}
                Err(message) => {
                    out.stderr_line(&message);
                    self.fault = Some(Fault::Tool);
                }
            }
        } else if !complete && self.updates_baseline {
            out.stderr_line(&format!(
                "{}: not updated, because the run did not complete",
                baseline::FILE_NAME
            ));
        }
    }
}

/// The options of `check`, `format`, or `lint`, with their resolved execution.
pub struct SourceCommand {
    pub input: command::Input,
    pub config_options: command::ConfigOptions,
    pub ignore_options: command::IgnoreOptions,
    pub filters: Vec<robusta_linter::LintFilter>,
    pub execution: Execution,
    /// `lint --rules`: list the rules instead of running them.
    pub list_rules: bool,
    pub report_unused_suppressions: command::ReportUnusedSuppressions,
    pub reporter: OutputFormat,
    pub debug: command::DebugOptions,
    pub warning_options: command::WarningOptions,
    pub runtime_options: command::RuntimeOptions,
    pub color: output_formatter::ColorPolicy,
}

pub struct CliRunner {
    options: SourceCommand,
}

impl CliRunner {
    pub const fn new(options: SourceCommand) -> Self {
        Self { options }
    }

    pub fn run(self, out: &mut Output) -> CliRunResult {
        let SourceCommand {
            input,
            config_options,
            ignore_options,
            filters,
            execution,
            list_rules,
            report_unused_suppressions,
            reporter,
            debug,
            warning_options,
            runtime_options,
            color,
        } = self.options;

        let started = Instant::now();
        if input.stdin_filepath.is_some()
            && let Some(conflict) =
                stdin_conflict(&input, &ignore_options, &runtime_options, execution)
        {
            out.stderr_line(&format!(
                "Error: `--stdin-filepath` cannot be combined with `{conflict}`"
            ));
            return CliRunResult::InvalidOptionWithStdin;
        }
        // A preview or a stdin fix writes to stdout, so the report goes to stderr.
        let writes_stdin = input.stdin_filepath.is_some() && execution.is_write();
        let report_stream = if writes_stdin || execution.preview_output().is_some() {
            ReportStream::Stderr
        } else {
            ReportStream::Stdout
        };
        let output_formatter = OutputFormatter::new(
            reporter,
            report_stream.style(&color),
            ReportStream::Stderr.style(&color),
        );
        if list_rules {
            return mode::run_rules(out, &config_options, &filters, &output_formatter);
        }
        let execution = match execution {
            Execution::Check(fix @ FixExecution::Write { .. }, baseline::Mode::Enforce)
                if input.stdin_filepath.is_none() =>
            {
                Execution::Check(fix, baseline::Mode::Prune)
            }
            Execution::Lint(fix @ FixExecution::Write { .. }, baseline::Mode::Enforce)
                if input.stdin_filepath.is_none() =>
            {
                Execution::Lint(fix, baseline::Mode::Prune)
            }
            _ => execution,
        };
        // One worker for the one stdin document, on the stack a file in a tree gets.
        let threads =
            if input.stdin_filepath.is_some() { Some(1) } else { runtime_options.threads };
        parallel::init_rayon(threads);
        let Ok(ignore_matcher) = walk::ignore_matcher(out, &ignore_options) else {
            return CliRunResult::FileSelectionFailed;
        };
        let features = execution.selection_features();
        let files = match &input.stdin_filepath {
            Some(path) => walk::stdin_file(out, path, &config_options, features, &filters),
            None => selected_files(
                out,
                &input.paths,
                &config_options,
                &ignore_matcher,
                runtime_options.no_error_on_unmatched_pattern,
                features,
                &filters,
            ),
        };
        let Ok(walk::Selection { files, run_options, mut scope }) = files else {
            return CliRunResult::FileSelectionFailed;
        };
        // `--deny-warnings` adds to the main configuration, and `--max-warnings` replaces it.
        let warning_options = &command::WarningOptions {
            deny_warnings: warning_options.deny_warnings || run_options.deny_warnings,
            max_warnings: warning_options.max_warnings.or(run_options.max_warnings),
            ..warning_options
        };
        let stdin_allocator = Allocator::new();
        let stdin = match input
            .stdin_filepath
            .as_ref()
            .map(|_| read_stdin(out, &stdin_allocator))
            .transpose()
        {
            Ok(stdin) => stdin,
            Err(result) => return result,
        };
        let report_no_files = |out: &mut Output, finished: Option<String>| {
            let summary = ExecutionSummary {
                elapsed: started.elapsed(),
                files: 0,
                rules: None,
                threads: rayon::current_num_threads(),
                rule_timings: None,
            };
            for end in [finished, output_formatter.execution_summary(&summary)].iter().flatten() {
                report_stream.write(out, end);
            }
        };
        if files.is_empty() {
            // An excluded document passes through unchanged.
            if writes_stdin && let Some(source) = stdin {
                out.stdout(source);
            }
            if stdin.is_some() || execution.baseline() != Some(baseline::Mode::Prune) {
                report_no_files(out, None);
                return CliRunResult::NoFilesSelected;
            }
        }
        // Validate the baseline before any source is written.
        let baseline = match execution.baseline().map(Baseline::load).transpose() {
            Ok(baseline) => baseline.flatten(),
            Err(message) => {
                out.stderr_line(&message);
                return CliRunResult::InvalidSuppressionBaseline;
            }
        };

        let mut fault = None;
        let mut deleted =
            baseline.as_ref().map_or_default(|baseline| baseline.deleted_files(&files));
        deleted.retain(|(path, _)| {
            scope.lints(out, path).unwrap_or_else(|()| {
                fault = Some(Fault::Tool);
                false
            })
        });

        // Without a store, rule dispatch reads no clock.
        let rule_timings = debug.contains(command::DebugOption::Timings).then(RuleTimingStore::new);
        let run = FileRun {
            execution,
            report_unused_suppressions: report_unused_suppressions
                .severity(run_options.report_unused_suppressions),
            rule_timings: rule_timings.as_ref(),
            baseline: baseline.as_ref(),
            stdin,
            reporter,
            color,
            allocator_pool: AllocatorPool::new(rayon::current_num_threads()),
        };
        let service = DiagnosticService::new(output_formatter.get_diagnostic_reporter())
            .with_quiet(warning_options.quiet)
            .with_silent(warning_options.silent)
            .with_max_warnings(warning_options.max_warnings);
        let mut totals = RunReport {
            service,
            report_stream,
            reporter,
            silent: warning_options.silent,
            updates_baseline: execution
                .baseline()
                .is_some_and(|mode| mode != baseline::Mode::Enforce),
            fault,
            baseline_records: Vec::new(),
            deleted: deleted.into_iter().peekable(),
            held: Vec::new(),
        };
        parallel::for_each_file(
            &files,
            |file| process_one(file, &run),
            |file, outcome| totals.absorb(out, file, outcome),
        );
        if let Some(baseline) = &baseline {
            totals.settle_baseline(out, baseline);
        }
        out.flush();
        let RunReport { mut service, fault, .. } = totals;
        let (diagnostics, finished) = service.finish();
        if files.is_empty() {
            // Such a run has a report only for the deleted files' allowances.
            report_no_files(out, finished.filter(|_| diagnostics.errors_count() > 0));
            return completed_result(&diagnostics, warning_options, fault);
        }
        let summary = ExecutionSummary {
            elapsed: started.elapsed(),
            files: files.len(),
            rules: resolved_rule_count(&files),
            threads: rayon::current_num_threads(),
            rule_timings: rule_timings.as_ref().map(RuleTimingStore::collect),
        };
        for end in [finished, output_formatter.execution_summary(&summary)].iter().flatten() {
            report_stream.write(out, end);
        }
        completed_result(&diagnostics, warning_options, fault)
    }
}

/// The run's outcome: a processing fault outranks the totals.
fn completed_result(
    diagnostics: &DiagnosticResult,
    options: &command::WarningOptions,
    fault: Option<Fault>,
) -> CliRunResult {
    let completed = finish_diagnostics(diagnostics, options);
    fault.map_or(completed, Fault::result)
}

/// The rule count, unless the run lints no file or nested configs disagree.
fn resolved_rule_count(files: &[SelectedFile]) -> Option<usize> {
    let mut counts = files.iter().filter_map(SelectedFile::linter).map(Linter::rule_count);
    let first = counts.next()?;
    counts.all(|count| count == first).then_some(first)
}

fn read_stdin<'a>(out: &mut Output, allocator: &'a Allocator) -> Result<&'a str, CliRunResult> {
    Source::read_from_reader(io::stdin().lock(), allocator)
        .and_then(|mut source| source_text(&mut source))
        .map_err(|error| {
            out.stderr_line(&format!("failed to read stdin: {error}"));
            CliRunResult::StdinReadFailed
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(
        fix_options: command::FixOptions,
        output: command::ChangeOutput,
        suppress_all: bool,
        prune: bool,
    ) -> Result<(FixExecution, baseline::Mode), CliRunResult> {
        rule_execution(&mut Output::stdio(), fix_options, output, suppress_all, prune)
    }

    #[test]
    fn rules_resolve_verification_and_each_fix_ceiling() {
        let enforce = baseline::Mode::Enforce;
        for (fix, unsafe_fixes) in [(false, false), (true, false), (false, true), (true, true)] {
            let options = command::FixOptions { fix, unsafe_fixes };
            let fix_kind = options.fix_kind();
            let write = match (fix, unsafe_fixes) {
                (true, _) => Ok((FixExecution::Write { fix_kind }, enforce)),
                (false, true) => Err(CliRunResult::InvalidOptionUnsafeFixesWithoutFix),
                (false, false) => Ok((FixExecution::Verify, enforce)),
            };
            assert_eq!(resolve(options, command::ChangeOutput::Default, false, false), write);
            for (flag, output) in [
                (command::ChangeOutput::Diff, PreviewOutput::Diff),
                (command::ChangeOutput::ListDifferent, PreviewOutput::ListDifferent),
            ] {
                let expected = if fix {
                    Err(CliRunResult::InvalidOptionFixWithPreview)
                } else {
                    Ok((FixExecution::Preview { output, fix_kind }, enforce))
                };
                assert_eq!(resolve(options, flag, false, false), expected);
            }
        }
    }

    /// Baseline updates combine with both fix ceilings, but not with each other or a preview.
    #[test]
    fn rules_resolve_baseline_updates() {
        for (fix, unsafe_fixes) in [(false, false), (true, false), (true, true)] {
            let options = command::FixOptions { fix, unsafe_fixes };
            let fix = if fix {
                FixExecution::Write { fix_kind: options.fix_kind() }
            } else {
                FixExecution::Verify
            };
            assert_eq!(
                resolve(options, command::ChangeOutput::Default, true, false),
                Ok((fix, baseline::Mode::SuppressAll)),
            );
            assert_eq!(
                resolve(options, command::ChangeOutput::Default, false, true),
                Ok((fix, baseline::Mode::Prune)),
            );
            assert_eq!(
                resolve(options, command::ChangeOutput::Default, true, true),
                Err(CliRunResult::InvalidOptionSuppressAllWithPrune),
            );
        }
        for output in [command::ChangeOutput::Diff, command::ChangeOutput::ListDifferent] {
            for (suppress_all, prune) in [(true, false), (false, true)] {
                assert_eq!(
                    resolve(
                        command::FixOptions { fix: false, unsafe_fixes: false },
                        output,
                        suppress_all,
                        prune,
                    ),
                    Err(CliRunResult::InvalidOptionBaselineUpdateWithPreview),
                );
            }
        }
    }
}
