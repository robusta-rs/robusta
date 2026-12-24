use std::fmt::{self, Write as _};
use std::io::{self, Read};
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::time::Instant;
use std::vec;

use robusta_allocator::{Allocator, AllocatorPool};
use robusta_diagnostics::{
    DiagnosticResult, DiagnosticService, FileReport, RobustaDiagnostic, Severity,
};
use robusta_formatter::Options;
use robusta_linter::{FixKind, LintDiagnostic, LintOptions, Linter, RuleTimingStore, apply_fixes};
use robusta_semantic::SemanticBuilder;

use crate::baseline::{self, Baseline};
use crate::output::Output;
use crate::output_formatter::{ExecutionSummary, OutputFormat, OutputFormatter, ReportStream};
use crate::parallel::{Buffer, Sink};
use crate::result::CliRunResult;
use crate::run::{FormatExecution, format_source, verify_formatted_source};
use crate::walk::{SelectedFile, selected_files};
use crate::{command, mode, output_formatter, parallel, walk};

/// Whether a failed file is the source's fault or the tool's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    Source,
    Tool,
}

impl Fault {
    /// A tool failure outranks a source failure.
    const fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Source, Self::Source) => Self::Source,
            _ => Self::Tool,
        }
    }

    const fn result(self) -> CliRunResult {
        match self {
            Self::Source => CliRunResult::SourceRejected,
            Self::Tool => CliRunResult::FileProcessingFailed,
        }
    }
}

/// A failure that ends processing of one file.
pub enum FileFailure {
    /// Java that parsing or semantic analysis rejected. Once a fix has run,
    /// `source` is the fixed text the errors point into.
    Rejected { source: String, errors: Vec<RobustaDiagnostic> },
    /// A read, write, or transformation the tool could not carry out.
    Tool { message: String },
}

impl FileFailure {
    pub(super) fn rejected(source: &str, errors: Vec<RobustaDiagnostic>) -> Self {
        Self::Rejected { source: source.to_owned(), errors }
    }

    fn tool(path: &Path, error: &impl fmt::Display) -> Self {
        Self::Tool { message: format!("{}: {error}", path.display()) }
    }

    const fn fault(&self) -> Fault {
        match self {
            Self::Rejected { .. } => Fault::Source,
            Self::Tool { .. } => Fault::Tool,
        }
    }

    fn report(&self, display_path: &Path) -> FileReport {
        match self {
            Self::Rejected { source, errors } => {
                output_formatter::rejected_source_report(display_path, source, errors)
            }
            Self::Tool { message } => output_formatter::tool_failure_report(display_path, message),
        }
    }
}

/// What a run does with source and the baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Execution {
    Check(FixExecution, baseline::Mode),
    Format(FormatExecution),
    Lint(FixExecution, baseline::Mode),
}

impl Execution {
    const fn selection_features(self) -> walk::SelectionFeatures {
        match self {
            Self::Check(..) => walk::SelectionFeatures::CHECK,
            Self::Format(_) => walk::SelectionFeatures::FORMAT,
            Self::Lint(..) => walk::SelectionFeatures::LINT,
        }
    }

    const fn is_write(self) -> bool {
        matches!(
            self,
            Self::Check(FixExecution::Write { .. }, _)
                | Self::Format(FormatExecution::Write)
                | Self::Lint(FixExecution::Write { .. }, _)
        )
    }

    const fn preview_output(self) -> Option<PreviewOutput> {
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

struct FileOutcome {
    /// The file's diagnostics, before `--quiet` and `--silent` filter them.
    report: Option<FileReport>,
    /// A processing failure, which `report` reports.
    fault: Option<Fault>,
    /// What an analyzed file contributes to the verdict on the baseline.
    baseline: Option<baseline::FileRecord>,
}

/// What every file in one run is processed and reported with.
struct FileRun<'run> {
    execution: Execution,
    report_unused_suppressions: Option<Severity>,
    rule_timings: Option<&'run RuleTimingStore>,
    baseline: Option<&'run Baseline>,
    /// The document read under `--stdin-filepath`, in place of the file's contents.
    stdin: Option<&'run str>,
    reporter: OutputFormat,
    warning_options: &'run command::WarningOptions,
    color: output_formatter::ColorPolicy,
    allocator_pool: AllocatorPool,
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
    held: Vec<(Buffer, FileOutcome)>,
}

impl RunReport {
    /// Whether the run updates the baseline instead of reporting its obsolete
    /// allowances, unless a later file fails.
    const fn will_update_baseline(&self) -> bool {
        self.updates_baseline && self.fault.is_none()
    }

    /// Take the outcome of one file, after those of the deleted files before
    /// it.
    fn absorb(
        &mut self,
        out: &mut Output,
        file: &SelectedFile,
        buffer: Buffer,
        outcome: FileOutcome,
    ) {
        self.absorb_deleted(out, Some(&file.path));
        self.absorb_outcome(out, buffer, outcome);
    }

    /// Take the outcomes of the deleted files before `path`, or of all that
    /// remain.
    fn absorb_deleted(&mut self, out: &mut Output, path: Option<&Path>) {
        while let Some((_, record)) =
            self.deleted.next_if(|(deleted, _)| path.is_none_or(|path| deleted.as_path() < path))
        {
            let outcome = FileOutcome { report: None, fault: None, baseline: Some(record) };
            self.absorb_outcome(out, Buffer::default(), outcome);
        }
    }

    /// Write one outcome, or hold it from the first obsolete allowance on while
    /// a later file decides whether that allowance is reported.
    fn absorb_outcome(&mut self, out: &mut Output, buffer: Buffer, outcome: FileOutcome) {
        if let Some(file_fault) = outcome.fault {
            self.fault = Some(self.fault.map_or(file_fault, |first| first.merge(file_fault)));
        }
        let is_obsolete = |record: &baseline::FileRecord| !record.stale.is_empty();
        if self.will_update_baseline()
            && (!self.held.is_empty() || outcome.baseline.as_ref().is_some_and(is_obsolete))
        {
            self.held.push((buffer, outcome));
            return;
        }
        self.write_held(out);
        self.write(out, &buffer, outcome);
    }

    fn write_held(&mut self, out: &mut Output) {
        for (buffer, outcome) in std::mem::take(&mut self.held) {
            self.write(out, &buffer, outcome);
        }
    }

    /// Write one file's output: its rendered diagnostics, and what processing
    /// it wrote.
    fn write(&mut self, out: &mut Output, buffer: &Buffer, outcome: FileOutcome) {
        let FileOutcome { mut report, baseline, .. } = outcome;
        if let Some(record) = &baseline
            && !record.stale.is_empty()
            && !self.will_update_baseline()
        {
            report = Some(output_formatter::with_stale_allowances(report, record));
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
        // Standard output, written first, carries the diagnostics before the
        // file's other output, and standard error after it.
        match stream {
            ReportStream::Stdout => {
                out.report(rendered, &failure_lines);
                buffer.write_to(out);
            }
            ReportStream::Stderr => {
                buffer.write_to(out);
                out.report("", rendered);
            }
        }
        self.baseline_records.extend(baseline);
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
        parallel::initialize(threads);
        let thread_count = parallel::thread_count();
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
                thread_count,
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
        let stdin = match input.stdin_filepath.as_ref().map(|_| read_stdin(out)).transpose() {
            Ok(stdin) => stdin,
            Err(result) => return result,
        };
        let report_no_files = |out: &mut Output, finished: Option<String>| {
            let summary = ExecutionSummary {
                elapsed: started.elapsed(),
                files: 0,
                rules: None,
                threads: thread_count,
                rule_timings: None,
            };
            for end in [finished, output_formatter.execution_summary(&summary)].iter().flatten() {
                report_stream.write(out, end);
            }
        };
        if files.is_empty() {
            // An excluded document passes through unchanged.
            if writes_stdin && let Some(source) = &stdin {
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
            stdin: stdin.as_deref(),
            reporter,
            warning_options,
            color,
            allocator_pool: AllocatorPool::new(thread_count),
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
            |file| {
                let mut buffer = Buffer::default();
                let outcome = process_one(&mut buffer, file, &run);
                (buffer, outcome)
            },
            |file, (buffer, outcome)| totals.absorb(out, file, buffer, outcome),
        );
        if let Some(baseline) = &baseline {
            settle_baseline(out, baseline, &run, &mut totals);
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
            threads: thread_count,
            rule_timings: rule_timings.as_ref().map(RuleTimingStore::collect),
        };
        for end in [finished, output_formatter.execution_summary(&summary)].iter().flatten() {
            report_stream.write(out, end);
        }
        completed_result(&diagnostics, warning_options, fault)
    }
}

/// Finish the report and, after a complete run, write the updated baseline.
fn settle_baseline(
    out: &mut Output,
    baseline: &Baseline,
    run: &FileRun<'_>,
    totals: &mut RunReport,
) {
    totals.absorb_deleted(out, None);
    totals.write_held(out);
    let complete = totals.fault.is_none();
    let settlement = baseline.settle(std::mem::take(&mut totals.baseline_records), complete);
    let silent = run.warning_options.silent;
    if settlement.exceeded > 0 && !silent {
        let (allowances, their) =
            if settlement.exceeded == 1 { ("allowance", "its") } else { ("allowances", "their") };
        out.stderr_line(&format!(
            "{}: {} {allowances} exceeded, so all of {their} findings are reported",
            baseline::FILE_NAME,
            settlement.exceeded
        ));
    }
    if let Some(allowances) = settlement.update {
        match baseline.write(&allowances) {
            Ok(action) if !silent => out.stderr_line(&format!("{}: {action}", baseline::FILE_NAME)),
            Ok(_) => {}
            Err(message) => {
                out.stderr_line(&message);
                totals.fault = Some(Fault::Tool);
            }
        }
    } else if !complete && run.execution.baseline() != Some(baseline::Mode::Enforce) {
        out.stderr_line(&format!(
            "{}: not updated, because the run did not complete",
            baseline::FILE_NAME
        ));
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

#[derive(Debug, Clone, Copy)]
enum DiagnosticSource {
    Original,
    Candidate,
}

struct ProcessedFile {
    original: String,
    candidate: String,
    diagnostics: Vec<LintDiagnostic>,
    diagnostic_source: DiagnosticSource,
    /// In a preview whose fixes change the original, the original's own
    /// diagnostics, which the run counts as it would without the preview,
    /// while it reports those the fixes leave.
    found: Option<Vec<LintDiagnostic>>,
    /// Whether formatting alone would change the original, which a run that
    /// writes nothing leaves as a formatting violation.
    unformatted: bool,
}

impl ProcessedFile {
    fn diagnostic_source(&self) -> &str {
        match self.diagnostic_source {
            DiagnosticSource::Original => &self.original,
            DiagnosticSource::Candidate => &self.candidate,
        }
    }
}

fn process_one(out: &mut impl Sink, file: &SelectedFile, run: &FileRun<'_>) -> FileOutcome {
    match processed_outcome(out, file, run) {
        Ok(outcome) => outcome,
        Err(failure) => failed_outcome(file, &failure),
    }
}

/// Report a processing failure.
fn failed_outcome(file: &SelectedFile, failure: &FileFailure) -> FileOutcome {
    let report = Some(failure.report(&file.display_path));
    FileOutcome { report, fault: Some(failure.fault()), baseline: None }
}

fn processed_outcome(
    out: &mut impl Sink,
    file: &SelectedFile,
    run: &FileRun<'_>,
) -> Result<FileOutcome, FileFailure> {
    let execution = run.execution;
    let mut processed = process_file(file, run)?;
    let changed = processed.candidate != processed.original;
    if execution.is_write() && run.stdin.is_some() {
        // A stdin document goes to stdout even when unchanged.
        out.stdout(&processed.candidate);
    } else if execution.is_write() && changed {
        std::fs::write(&file.path, &processed.candidate)
            .map_err(|error| FileFailure::tool(&file.display_path, &error))?;
    }
    // Filter after fixing, so an allowance never blocks a fix. A file the run
    // does not lint says nothing about its allowances.
    let baseline = run.baseline.filter(|_| file.linter().is_some()).and_then(|baseline| {
        let record = baseline.apply(&file.path, &mut processed.diagnostics);
        match &mut processed.found {
            Some(found) => baseline.apply(&file.path, found),
            None => record,
        }
    });

    report_source_change(out, file, run, &processed, changed);

    let report = processed_report(file, run, &processed);
    Ok(FileOutcome { report, fault: None, baseline })
}

/// Report what processing left of a file's diagnostics.
fn processed_report(
    file: &SelectedFile,
    run: &FileRun<'_>,
    processed: &ProcessedFile,
) -> Option<FileReport> {
    let unformatted = processed.unformatted && !run.execution.is_write();
    let format = unformatted.then(output_formatter::format_diagnostic);
    let preview = run.execution.preview_output().is_some();
    // A preview exits as the run without it would, so it counts the original's
    // diagnostics while it reports those its fixes leave.
    let found = preview.then(|| {
        let found = processed.found.as_ref().unwrap_or(&processed.diagnostics);
        let found = found.iter().map(LintDiagnostic::diagnostic);
        format.iter().chain(found).map(|diagnostic| diagnostic.severity).collect()
    });
    // With the default reporter, the diff or path a preview writes stands for
    // the `format` diagnostic.
    let format = format.filter(|_| !preview || run.reporter != OutputFormat::Default);
    let source = processed.diagnostic_source();
    let format = format
        .map(|format| run.reporter.wrap_format_diagnostic(&file.display_path, source, format));
    let lint = processed.diagnostics.iter().map(LintDiagnostic::diagnostic).cloned().collect();
    output_formatter::file_report(&file.display_path, source, format, lint, found)
}

fn process_file(file: &SelectedFile, run: &FileRun<'_>) -> Result<ProcessedFile, FileFailure> {
    let original = match run.stdin {
        Some(source) => source.to_owned(),
        None => read_source(&file.path, &file.display_path)?,
    };
    // Every file under `format`, and a file `check` formats but does not lint.
    let (Execution::Check(fix, _) | Execution::Lint(fix, _), Some(linter)) =
        (run.execution, file.linter())
    else {
        let options = file.format_options().expect("selection drops a file no tool processes");
        let candidate = format_source(&run.allocator_pool, &original, options)?;
        return Ok(ProcessedFile {
            unformatted: candidate != original,
            original,
            candidate,
            diagnostics: Vec::new(),
            diagnostic_source: DiagnosticSource::Original,
            found: None,
        });
    };
    let pass = LintPass {
        linter,
        report_unused_suppressions: run.report_unused_suppressions,
        timings: run.rule_timings,
        allocator_pool: &run.allocator_pool,
    };
    let options = file.format_options();
    // The original as the run without fixes sees it: its findings and, where
    // the run formats, its formatted form.
    let (found, formatted) = match options {
        Some(options) => {
            let Analysis { formatted, diagnostics } = analyze_source(&original, options, pass)?;
            (diagnostics, Some(formatted))
        }
        None => (lint_source(&original, pass)?, None),
    };
    let unformatted = formatted.as_ref().is_some_and(|formatted| *formatted != original);
    let (fix_kind, preview) = match fix {
        FixExecution::Verify => {
            return Ok(ProcessedFile {
                candidate: formatted.unwrap_or_else(|| original.clone()),
                original,
                diagnostics: found,
                diagnostic_source: DiagnosticSource::Original,
                found: None,
                unformatted,
            });
        }
        FixExecution::Preview { fix_kind, .. } => (fix_kind, true),
        FixExecution::Write { fix_kind } => (fix_kind, false),
    };
    let fixed = transform_lint_source(&file.display_path, &original, found, pass, fix_kind)?;
    let fixed = match (options, formatted) {
        (Some(options), Some(formatted)) => format_fixed_source(fixed, formatted, options, pass)?,
        _ => fixed,
    };
    Ok(ProcessedFile {
        original,
        candidate: fixed.code,
        diagnostics: fixed.diagnostics,
        diagnostic_source: DiagnosticSource::Candidate,
        found: fixed.found.filter(|_| preview),
        unformatted,
    })
}

fn report_source_change(
    out: &mut impl Sink,
    file: &SelectedFile,
    run: &FileRun<'_>,
    processed: &ProcessedFile,
    changed: bool,
) {
    if !changed {
        return;
    }
    match run.execution.preview_output() {
        Some(PreviewOutput::Diff) => {
            output_formatter::print_unified_diff(
                out,
                &file.display_path,
                &processed.original,
                &processed.candidate,
                ReportStream::Stdout.color(&run.color),
            );
        }
        Some(PreviewOutput::ListDifferent) => {
            out.stdout_line(&file.display_path.display().to_string());
        }
        None => {}
    }
}

/// Passes a fix run makes at most, which stops fixes that undo each other.
const MAX_FIX_PASSES: usize = 10;

/// A source after its fixes.
struct Fixed {
    code: String,
    /// The diagnostics that remain in `code`.
    diagnostics: Vec<LintDiagnostic>,
    /// The source's own diagnostics, where `code` differs from it.
    found: Option<Vec<LintDiagnostic>>,
}

/// Apply the fixes of `found`, the diagnostics of `source`, then lint and fix
/// the result again until a pass changes nothing or [`MAX_FIX_PASSES`] passes
/// ran, so a fix that was skipped or that another fix exposed applies in the
/// same run.
fn transform_lint_source(
    path: &Path,
    source: &str,
    found: Vec<LintDiagnostic>,
    pass: LintPass<'_>,
    fix_kind: FixKind,
) -> Result<Fixed, FileFailure> {
    let mut candidate = source.to_owned();
    let mut remaining = None;
    for _ in 0..MAX_FIX_PASSES {
        let diagnostics = remaining.as_ref().unwrap_or(&found);
        let fixed = apply_fixes(&candidate, diagnostics, fix_kind)
            .map_err(|error| FileFailure::tool(path, &error))?;
        if fixed.code == candidate {
            break;
        }
        let fixed = fixed.code.into_owned();
        remaining = Some(lint_source(&fixed, pass)?);
        candidate = fixed;
    }
    Ok(match remaining {
        Some(diagnostics) => Fixed { code: candidate, diagnostics, found: Some(found) },
        None => Fixed { code: candidate, diagnostics: found, found: None },
    })
}

/// Format a source after its lint fixes, given the source's own `formatted`
/// form, and lint the result again where formatting changed it.
fn format_fixed_source(
    fixed: Fixed,
    formatted: String,
    options: &Options,
    pass: LintPass<'_>,
) -> Result<Fixed, FileFailure> {
    let code = match fixed.found {
        Some(_) => format_source(pass.allocator_pool, &fixed.code, options)?,
        None => formatted,
    };
    if code == fixed.code {
        return Ok(fixed);
    }
    let diagnostics = if pass.is_empty() { Vec::new() } else { lint_source(&code, pass)? };
    Ok(Fixed { code, diagnostics, found: Some(fixed.found.unwrap_or(fixed.diagnostics)) })
}

struct Analysis {
    formatted: String,
    diagnostics: Vec<LintDiagnostic>,
}

fn analyze_source(
    source: &str,
    options: &Options,
    pass: LintPass<'_>,
) -> Result<Analysis, FileFailure> {
    with_parsed_source(pass.allocator_pool, source, |allocator, result| {
        let unit = &result.unit;
        let diagnostics = if pass.is_empty() { Vec::new() } else { pass.run(result)? };
        let formatted = robusta_formatter::format_compilation_unit(allocator, unit, options);
        verify_formatted_source(source, &formatted, options);
        Ok(Analysis { formatted, diagnostics })
    })?
}

/// Run `operation` over a cleanly parsed tree, in an arena leased from
/// `allocator_pool` that holds the tree and returns to the pool afterwards.
///
/// A recovered tree fails too: formatting and linting need source the parser
/// accepted whole.
pub fn with_parsed_source<T>(
    allocator_pool: &AllocatorPool,
    source: &str,
    operation: impl FnOnce(&Allocator, &robusta_parser::ParseResult<'_>) -> T,
) -> Result<T, FileFailure> {
    let allocator = allocator_pool.get();
    let result = robusta_parser::parse(&allocator, source);
    if result.status != robusta_parser::ParseStatus::Clean {
        return Err(FileFailure::rejected(source, result.errors));
    }
    Ok(operation(&allocator, &result))
}

fn read_stdin(out: &mut Output) -> Result<String, CliRunResult> {
    let mut source = String::new();
    io::stdin().read_to_string(&mut source).map_err(|error| {
        out.stderr_line(&format!("failed to read stdin: {error}"));
        CliRunResult::StdinReadFailed
    })?;
    Ok(source)
}

// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/apps/oxfmt/src/core/utils.rs
fn read_source(path: &Path, display_path: &Path) -> Result<String, FileFailure> {
    let bytes = std::fs::read(path).map_err(|error| FileFailure::tool(display_path, &error))?;
    if simdutf8::basic::from_utf8(&bytes).is_err() {
        return Err(FileFailure::tool(
            display_path,
            &io::Error::new(io::ErrorKind::InvalidData, "stream did not contain valid UTF-8"),
        ));
    }
    // SAFETY: simdutf8 validated these exact bytes, which have not been modified.
    Ok(unsafe { String::from_utf8_unchecked(bytes) })
}

/// What every lint pass over one file shares.
#[derive(Clone, Copy)]
struct LintPass<'run> {
    linter: &'run Linter,
    report_unused_suppressions: Option<Severity>,
    timings: Option<&'run RuleTimingStore>,
    allocator_pool: &'run AllocatorPool,
}

impl LintPass<'_> {
    /// Whether the pass runs no rule and audits no suppression, so `check`
    /// formats the file without analyzing it.
    fn is_empty(&self) -> bool {
        self.linter.is_empty() && self.report_unused_suppressions.is_none()
    }

    /// Lint cleanly parsed source, or fail with the errors semantic analysis
    /// finds, without running any rule.
    fn run(
        self,
        result: &robusta_parser::ParseResult<'_>,
    ) -> Result<Vec<LintDiagnostic>, FileFailure> {
        let ret = SemanticBuilder::new().build(&result.unit);
        if !ret.diagnostics.is_empty() {
            return Err(FileFailure::rejected(result.unit.source_text, ret.diagnostics));
        }
        Ok(self.linter.lint_with_options(
            &ret.semantic,
            LintOptions {
                report_unused_suppressions: self.report_unused_suppressions,
                timings: self.timings,
            },
        ))
    }
}

fn lint_source(source: &str, pass: LintPass<'_>) -> Result<Vec<LintDiagnostic>, FileFailure> {
    with_parsed_source(pass.allocator_pool, source, |_, result| pass.run(result))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parse_returns_an_empty_arena_for_the_next_file() {
        let pool = AllocatorPool::new(1);

        let used = with_parsed_source(&pool, "class A {}\n", |allocator, _| allocator.used_bytes());
        assert!(used.is_ok_and(|used| used > 0));
        let retained = {
            let arena = pool.get();
            assert_eq!(arena.used_bytes(), 0);
            arena.capacity()
        };
        assert!(retained > 0);

        let failed = with_parsed_source(&pool, "class {\n", |_, _| ());
        assert!(matches!(failed, Err(FileFailure::Rejected { .. })));
        let arena = pool.get();
        assert_eq!(arena.used_bytes(), 0);
        assert_eq!(arena.capacity(), retained);
    }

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
