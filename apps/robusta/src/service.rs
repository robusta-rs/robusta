use std::borrow::Cow;
use std::fmt;
use std::io;
use std::path::Path;

use robusta_allocator::{Allocator, AllocatorPool};
use robusta_diagnostics::{FileReport, RobustaDiagnostic};
use robusta_formatter::Options;
use robusta_linter::{FixKind, LintDiagnostic, LintOptions, Linter, apply_fixes};
use robusta_parser::{ParserReturn, Source};
use robusta_semantic::SemanticBuilder;

use crate::baseline::{self, Baseline};
use crate::command::PreviewOutput;
use crate::lint::{Execution, FixExecution};
use crate::output_formatter::{self, OutputFormat, ReportStream};
use crate::result::CliRunResult;
use crate::walk::SelectedFile;

/// Whether a failed file is the source's fault or the tool's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Source,
    Tool,
}

impl Fault {
    /// A tool failure outranks a source failure.
    pub const fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Source, Self::Source) => Self::Source,
            _ => Self::Tool,
        }
    }

    pub const fn result(self) -> CliRunResult {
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
    fn rejected(source: &str, errors: Vec<RobustaDiagnostic>) -> Self {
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

    fn report(self, reporter: OutputFormat, display_path: &Path) -> FileReport {
        match self {
            Self::Rejected { source, errors } => {
                FileReport::new(reporter.wrap_diagnostics(display_path, &source, errors))
            }
            // The diagnostic has no label, so `message` names the path.
            Self::Tool { message } => {
                let errors = vec![RobustaDiagnostic::error(message)];
                FileReport::new(reporter.wrap_diagnostics(display_path, "", errors)).with_failure()
            }
        }
    }
}

pub struct FileOutcome {
    /// What processing leaves for standard output: a preview of the file, or
    /// the document of a stdin fix. Its report then goes to standard error.
    pub output: String,
    /// The file's diagnostics, before `--quiet` and `--silent` filter them.
    pub report: FileReport,
    /// A processing failure, which `report` reports.
    pub fault: Option<Fault>,
    /// What an analyzed file contributes to the verdict on the baseline.
    pub baseline: Option<baseline::FileRecord>,
}

/// What every file in one run is processed and reported with.
pub struct FileRun<'run> {
    pub execution: Execution,
    pub lint_options: LintOptions<'run>,
    pub baseline: Option<&'run Baseline>,
    /// The document read under `--stdin-filepath`, in place of the file's contents.
    pub stdin: Option<&'run str>,
    pub reporter: OutputFormat,
    pub color: output_formatter::ColorPolicy,
    pub allocator_pool: AllocatorPool,
}

struct ProcessedFile<'a> {
    original: &'a str,
    /// The file after its fixes and formatting, owned when they changed it.
    candidate: Cow<'a, str>,
    /// The diagnostics of the candidate in a run that writes it, and otherwise
    /// of the original.
    diagnostics: Vec<LintDiagnostic>,
    /// Whether formatting alone would change the original, which a run that
    /// writes nothing leaves as a formatting violation.
    unformatted: bool,
}

pub fn process_one(file: &SelectedFile, run: &FileRun<'_>) -> FileOutcome {
    match processed_outcome(file, run) {
        Ok(outcome) => outcome,
        Err(failure) => failed_outcome(file, run, failure),
    }
}

/// Report a processing failure.
fn failed_outcome(file: &SelectedFile, run: &FileRun<'_>, failure: FileFailure) -> FileOutcome {
    let fault = Some(failure.fault());
    let report = failure.report(run.reporter, &file.display_path);
    FileOutcome { output: String::new(), report, fault, baseline: None }
}

fn processed_outcome(file: &SelectedFile, run: &FileRun<'_>) -> Result<FileOutcome, FileFailure> {
    let execution = run.execution;
    // Holds the file's source and its first tree.
    let allocator = run.allocator_pool.get();
    let mut processed = process_file(file, run, &allocator)?;
    if execution.is_write()
        && run.stdin.is_none()
        && let Cow::Owned(candidate) = &processed.candidate
    {
        std::fs::write(&file.path, candidate)
            .map_err(|error| FileFailure::tool(&file.display_path, &error))?;
    }
    // Filter after fixing, so an allowance never blocks a fix. A file the run
    // does not lint says nothing about its allowances.
    let baseline = run
        .baseline
        .filter(|_| file.linter().is_some())
        .and_then(|baseline| baseline.apply(&file.path, &mut processed.diagnostics))
        .map(|(record, _)| record);

    let output = processed_output(file, run, &processed);
    let report = processed_report(file, run, processed);
    Ok(FileOutcome { output, report, fault: None, baseline })
}

/// Report a file's diagnostics. A preview reports what the run without it would.
fn processed_report(
    file: &SelectedFile,
    run: &FileRun<'_>,
    processed: ProcessedFile<'_>,
) -> FileReport {
    let ProcessedFile { original, candidate, diagnostics, unformatted } = processed;
    let is_write = run.execution.is_write();
    let source = if is_write {
        &candidate
    } else if diagnostics.is_empty() && run.reporter != OutputFormat::Default {
        // Only the default format draws the source of a `format` diagnostic, so
        // the others keep no copy for it alone.
        ""
    } else {
        original
    };
    let mut report = FileReport::default();
    let mut errors = Vec::new();
    if unformatted && !is_write {
        let format = output_formatter::format_diagnostic();
        if run.reporter == OutputFormat::Default && run.execution.preview_output().is_some() {
            // The diff or path a preview writes stands for the diagnostic,
            // which still counts.
            report = report.with_unlisted(format.severity);
        } else {
            errors.push(format);
        }
    }
    errors.extend(diagnostics.into_iter().map(RobustaDiagnostic::from));
    if !errors.is_empty() {
        report.add_diagnostics(run.reporter.wrap_diagnostics(&file.display_path, source, errors));
    }
    report
}

fn process_file<'a>(
    file: &SelectedFile,
    run: &FileRun<'_>,
    allocator: &'a Allocator,
) -> Result<ProcessedFile<'a>, FileFailure> {
    let failure = |error| FileFailure::tool(&file.display_path, &error);
    let mut source = match run.stdin {
        Some(source) => Source::from_str(source, allocator),
        None => Source::read_from_file(&file.path, allocator).map_err(failure)?,
    };
    let original = source_text(&mut source).map_err(failure)?;
    let options = file.format_options();
    let lint = match run.execution {
        Execution::Check(fix, _) | Execution::Lint(fix, _) => file.linter().map(|linter| {
            let allocator_pool = &run.allocator_pool;
            let pass =
                LintPass { linter, options: run.lint_options, allocator_pool, unfixed_rules: &[] };
            (fix, pass)
        }),
        Execution::Format(_) => None,
    };
    // `check` only formats a file that no rule runs on, without analyzing it.
    let Some((fix, pass)) = lint.filter(|(_, pass)| options.is_none() || !pass.is_empty()) else {
        let options = options.expect("selection drops a file no tool processes");
        let formatted = Some(format_source(source, options)?).filter(|text| text != original);
        return Ok(ProcessedFile {
            original,
            unformatted: formatted.is_some(),
            candidate: formatted.map_or(Cow::Borrowed(original), Cow::Owned),
            diagnostics: Vec::new(),
        });
    };
    // The original as the run without fixes sees it: its findings and, where
    // formatting changes it, its formatted form.
    let result = parse_source(source)?;
    let found = pass.run(&result)?;
    let formatted = options
        .map(|options| format_parsed(allocator, &result, options))
        .filter(|text| text != original);
    let unformatted = formatted.is_some();
    let fixed = match fix {
        FixExecution::Verify => None,
        FixExecution::Preview { fix_kind, .. } | FixExecution::Write { fix_kind } => {
            transform_lint_source(&file.display_path, original, &found, pass, fix_kind)?
        }
    };
    let formatted = match (&fixed, options) {
        (Some(fixed), Some(options)) => {
            Some(format_text(&fixed.code, options, pass.allocator_pool)?)
                .filter(|text| *text != fixed.code)
        }
        _ => formatted,
    };
    let (fixed, remaining) = fixed.map(|fixed| (fixed.code, fixed.diagnostics)).unzip();
    // A run that writes the file reports what remains in the text it writes.
    let diagnostics = match &formatted {
        _ if !run.execution.is_write() => found,
        Some(formatted) => lint_text(formatted, pass)?,
        None => remaining.unwrap_or(found),
    };
    let candidate = formatted
        .or(fixed)
        .filter(|text| text != original)
        .map_or(Cow::Borrowed(original), Cow::Owned);
    Ok(ProcessedFile { original, candidate, diagnostics, unformatted })
}

/// What a processed file leaves for standard output.
fn processed_output(
    file: &SelectedFile,
    run: &FileRun<'_>,
    processed: &ProcessedFile<'_>,
) -> String {
    match (run.execution.preview_output(), &processed.candidate) {
        (Some(PreviewOutput::Diff), Cow::Owned(candidate)) => output_formatter::unified_diff(
            &file.display_path,
            processed.original,
            candidate,
            ReportStream::Stdout.color(&run.color),
        ),
        (Some(PreviewOutput::ListDifferent), Cow::Owned(_)) => {
            format!("{}\n", file.display_path.display())
        }
        // A stdin document goes to stdout even when unchanged.
        (None, candidate) if run.stdin.is_some() && run.execution.is_write() => {
            candidate.to_string()
        }
        _ => String::new(),
    }
}

/// Passes a fix run makes at most, which stops fixes that undo each other.
const MAX_FIX_PASSES: usize = 10;

/// A source after its fixes.
pub struct Fixed {
    pub code: String,
    /// The diagnostics that remain in `code`.
    pub diagnostics: Vec<LintDiagnostic>,
}

/// Apply the fixes of `found`, the diagnostics of `source`, then lint and fix
/// the result again until a pass changes nothing or [`MAX_FIX_PASSES`] passes
/// ran, so a fix that was skipped or that another fix exposed applies in the
/// same run. `None` means that no fix changed `source`.
pub fn transform_lint_source(
    path: &Path,
    source: &str,
    found: &[LintDiagnostic],
    pass: LintPass<'_>,
    fix_kind: FixKind,
) -> Result<Option<Fixed>, FileFailure> {
    let mut last: Option<Fixed> = None;
    for _ in 0..MAX_FIX_PASSES {
        let (code, diagnostics) = match &last {
            Some(fixed) => (fixed.code.as_str(), fixed.diagnostics.as_slice()),
            None => (source, found),
        };
        let fixed =
            apply_fixes(code, diagnostics.iter().filter(|found| pass.fixes(found)), fix_kind)
                .map_err(|error| FileFailure::tool(path, &error))?;
        if fixed.code == code {
            break;
        }
        let code = fixed.code.into_owned();
        let diagnostics = lint_text(&code, pass)?;
        last = Some(Fixed { code, diagnostics });
    }
    Ok(last)
}

/// Parse `source`, failing unless the parser accepted it whole, as formatting
/// and linting need.
fn parse_source(source: Source<'_>) -> Result<ParserReturn<'_>, FileFailure> {
    let result = source.parse();
    if !result.diagnostics.is_empty() {
        return Err(FileFailure::rejected(result.unit.source_text, result.diagnostics));
    }
    Ok(result)
}

/// Check only the syntax of a text that an editor holds, in an arena of its own.
pub fn check_syntax(text: &str, allocator_pool: &AllocatorPool) -> Result<(), FileFailure> {
    let allocator = allocator_pool.get();
    parse_source(Source::from_str(text, &allocator)).map(drop)
}

/// Format a text that fixing produced, or that an editor holds, in an arena of
/// its own.
pub fn format_text(
    text: &str,
    options: &Options,
    allocator_pool: &AllocatorPool,
) -> Result<String, FileFailure> {
    let allocator = allocator_pool.get();
    format_source(Source::from_str(text, &allocator), options)
}

fn format_source(source: Source<'_>, options: &Options) -> Result<String, FileFailure> {
    let allocator = source.allocator();
    let result = parse_source(source)?;
    Ok(format_parsed(allocator, &result, options))
}

fn format_parsed<'a>(
    allocator: &'a Allocator,
    result: &'a ParserReturn<'a>,
    options: &Options,
) -> String {
    let formatted = robusta_formatter::format_compilation_unit(allocator, &result.unit, options);
    verify_formatted_source(result.unit.source_text, &formatted, options);
    formatted
}

/// Run the opt-in formatter safety nets at the application boundary, on each
/// file's final output. Both features are off by default: the source-integrity
/// pass lexes each revision once and parses one that has a documentation
/// comment, while idempotency deliberately pays for a second parse and format
/// only when requested.
#[cfg_attr(
    not(all(feature = "detect_code_removal", feature = "check_idempotency")),
    expect(unused_variables)
)]
fn verify_formatted_source(source: &str, formatted: &str, options: &Options) {
    #[cfg(feature = "detect_code_removal")]
    if let Err(error) = robusta_formatter::detect_code_removal(source, formatted) {
        unreachable!("formatter source-integrity failure:\n{error}");
    }

    #[cfg(feature = "check_idempotency")]
    {
        let failure = match robusta_formatter::check_idempotency(formatted, options) {
            Err(error) => Some(format!("formatted output parse diagnostics: {error:?}")),
            Ok(report) => report.failure_message(),
        };
        if let Some(error) = failure {
            unreachable!("formatter idempotency failure:\n{error}");
        }
    }
}

/// Get the text of a source that was read, with the error of
/// [`read_to_string`](io::Read::read_to_string) when it is not UTF-8.
pub fn source_text<'a>(source: &mut Source<'a>) -> io::Result<&'a str> {
    source.as_str().map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidData, "stream did not contain valid UTF-8")
    })
}

/// What every lint pass over one file shares.
#[derive(Clone, Copy)]
pub struct LintPass<'run> {
    pub linter: &'run Linter,
    pub options: LintOptions<'run>,
    pub allocator_pool: &'run AllocatorPool,
    /// Rules whose findings a fix run reports without fixing them.
    pub unfixed_rules: &'run [&'static str],
}

impl LintPass<'_> {
    /// Whether the pass runs no rule and audits no suppression.
    fn is_empty(&self) -> bool {
        self.linter.is_empty() && self.options.report_unused_suppressions.is_none()
    }

    /// Whether a fix run applies the fix of `found`.
    fn fixes(&self, found: &LintDiagnostic) -> bool {
        let rule = found.diagnostic().code.as_deref();
        !self.unfixed_rules.iter().any(|&unfixed| rule == Some(unfixed))
    }

    /// Lint cleanly parsed source, or fail with the errors semantic analysis
    /// finds, without running any rule.
    fn run(self, result: &ParserReturn<'_>) -> Result<Vec<LintDiagnostic>, FileFailure> {
        let ret = SemanticBuilder::new().build(&result.unit);
        if !ret.diagnostics.is_empty() {
            return Err(FileFailure::rejected(result.unit.source_text, ret.diagnostics));
        }
        Ok(self.linter.lint_with_options(&ret.semantic, self.options))
    }
}

/// Lint a text that fixing or formatting produced, or that an editor holds, in
/// an arena of its own.
pub fn lint_text(text: &str, pass: LintPass<'_>) -> Result<Vec<LintDiagnostic>, FileFailure> {
    let allocator = pass.allocator_pool.get();
    pass.run(&parse_source(Source::from_str(text, &allocator))?)
}
