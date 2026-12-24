use std::fmt;
use std::io;
use std::path::Path;

use robusta_allocator::{Allocator, AllocatorPool};
use robusta_diagnostics::{DiagnosticService, Error, FileReport, RobustaDiagnostic, Severity};
use robusta_formatter::Options;
use robusta_linter::{FixKind, LintDiagnostic, LintOptions, Linter, RuleTimingStore, apply_fixes};
use robusta_semantic::SemanticBuilder;

use crate::baseline::{self, Baseline};
use crate::lint::{Execution, FixExecution, PreviewOutput};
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
enum FileFailure {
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

    fn report(&self, reporter: OutputFormat, display_path: &Path) -> FileReport {
        match self {
            Self::Rejected { source, errors } => {
                FileReport::new(reporter.wrap_diagnostics(display_path, source, errors.clone()))
            }
            // The diagnostic has no label, so `message` names the path.
            Self::Tool { message } => {
                let diagnostic = RobustaDiagnostic::error(message.clone());
                let diagnostics = reporter.wrap_diagnostics(display_path, "", vec![diagnostic]);
                FileReport::new(diagnostics).with_failure()
            }
        }
    }
}

pub struct FileOutcome {
    /// What processing leaves for standard output: a preview of the file, or
    /// the document of a stdin fix. Its report then goes to standard error.
    pub output: String,
    /// The file's diagnostics, before `--quiet` and `--silent` filter them.
    pub report: Option<FileReport>,
    /// A processing failure, which `report` reports.
    pub fault: Option<Fault>,
    /// What an analyzed file contributes to the verdict on the baseline.
    pub baseline: Option<baseline::FileRecord>,
}

/// What every file in one run is processed and reported with.
pub struct FileRun<'run> {
    pub execution: Execution,
    pub report_unused_suppressions: Option<Severity>,
    pub rule_timings: Option<&'run RuleTimingStore>,
    pub baseline: Option<&'run Baseline>,
    /// The document read under `--stdin-filepath`, in place of the file's contents.
    pub stdin: Option<&'run str>,
    pub reporter: OutputFormat,
    pub color: output_formatter::ColorPolicy,
    pub allocator_pool: AllocatorPool,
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

pub fn process_one(file: &SelectedFile, run: &FileRun<'_>) -> FileOutcome {
    match processed_outcome(file, run) {
        Ok(outcome) => outcome,
        Err(failure) => failed_outcome(file, run, &failure),
    }
}

/// Report a processing failure.
fn failed_outcome(file: &SelectedFile, run: &FileRun<'_>, failure: &FileFailure) -> FileOutcome {
    let report = Some(failure.report(run.reporter, &file.display_path));
    FileOutcome { output: String::new(), report, fault: Some(failure.fault()), baseline: None }
}

fn processed_outcome(file: &SelectedFile, run: &FileRun<'_>) -> Result<FileOutcome, FileFailure> {
    let execution = run.execution;
    let mut processed = process_file(file, run)?;
    let changed = processed.candidate != processed.original;
    if execution.is_write() && run.stdin.is_none() && changed {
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

    let report = processed_report(file, run, &processed);
    let output = processed_output(file, run, processed, changed);
    Ok(FileOutcome { output, report, fault: None, baseline })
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
        .map(|format| wrap_format_diagnostic(run.reporter, &file.display_path, source, format));
    let lint = processed.diagnostics.iter().map(LintDiagnostic::diagnostic).cloned().collect();
    file_report(run.reporter, &file.display_path, source, format, lint, found)
}

/// Attach the display path to a file's [`format_diagnostic`](output_formatter::format_diagnostic).
///
/// Only the default format draws the source, so the others keep no copy.
fn wrap_format_diagnostic(
    reporter: OutputFormat,
    display_path: &Path,
    source: &str,
    format: RobustaDiagnostic,
) -> Error {
    let source = if reporter == OutputFormat::Default { source } else { "" };
    format.with_source_code(DiagnosticService::named_source(
        display_path,
        source,
        reporter.takes_url(),
    ))
}

/// Build a file's report, or `None` when there is nothing to report or count.
///
/// In a preview, `found` holds the original's severities, counted instead of
/// `diagnostics`.
fn file_report(
    reporter: OutputFormat,
    display_path: &Path,
    source: &str,
    format: Option<Error>,
    diagnostics: Vec<RobustaDiagnostic>,
    found: Option<Vec<Severity>>,
) -> Option<FileReport> {
    let counts_found = found.as_ref().is_some_and(|found| !found.is_empty());
    if format.is_none() && diagnostics.is_empty() && !counts_found {
        return None;
    }

    let mut errors = Vec::from_iter(format);
    if !diagnostics.is_empty() {
        errors.extend(reporter.wrap_diagnostics(display_path, source, diagnostics));
    }
    let report = FileReport::new(errors);
    Some(match found {
        Some(found) => report.with_found(found),
        None => report,
    })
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

/// What a processed file leaves for standard output.
fn processed_output(
    file: &SelectedFile,
    run: &FileRun<'_>,
    processed: ProcessedFile,
    changed: bool,
) -> String {
    match run.execution.preview_output() {
        Some(PreviewOutput::Diff) if changed => output_formatter::unified_diff(
            &file.display_path,
            &processed.original,
            &processed.candidate,
            ReportStream::Stdout.color(&run.color),
        ),
        Some(PreviewOutput::ListDifferent) if changed => {
            format!("{}\n", file.display_path.display())
        }
        // A stdin document goes to stdout even when unchanged.
        None if run.stdin.is_some() && run.execution.is_write() => processed.candidate,
        _ => String::new(),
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
fn with_parsed_source<T>(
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

fn format_source(
    allocator_pool: &AllocatorPool,
    source: &str,
    options: &Options,
) -> Result<String, FileFailure> {
    with_parsed_source(allocator_pool, source, |allocator, result| {
        let formatted =
            robusta_formatter::format_compilation_unit(allocator, &result.unit, options);
        verify_formatted_source(source, &formatted, options);
        formatted
    })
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
    use robusta_diagnostics::reporter::Info;
    use robusta_span::Span;

    use crate::output_formatter::{format_diagnostic, test_support::position};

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

    /// A parse error is positioned like a rule's diagnostic, but carries no
    /// rule identity.
    #[test]
    fn a_parse_failure_reports_positioned_ruleless_findings() {
        let source = "class Broken {\n    int ;\n}\n";
        let errors =
            vec![RobustaDiagnostic::error("expected a member name").with_label(Span::new(24, 24))];

        let report = FileFailure::rejected(source, errors)
            .report(OutputFormat::Default, Path::new("Broken.java"));

        assert!(!report.is_failure());
        let [error] = report.diagnostics() else { panic!("one error, one diagnostic") };
        let info = Info::new(error);
        assert_eq!((info.rule_id, info.start), (None, position(2, 10)));
        assert!(report.counted().eq([Severity::Error]));
    }

    /// A tool-side failure names a file it never opened, so it has no position
    /// and no excerpt to point into.
    #[test]
    fn a_tool_failure_reports_one_positionless_finding() {
        let failure = FileFailure::Tool { message: "Locked.java: Permission denied".to_owned() };
        let report = failure.report(OutputFormat::Gitlab, Path::new("Locked.java"));

        assert!(report.is_failure());
        let [failure] = report.diagnostics() else { panic!("a tool failure is one diagnostic") };
        let info = Info::new(failure);
        assert_eq!((info.rule_id, info.severity), (None, Severity::Error));
        assert_eq!((info.start, info.filename.as_str()), (position(0, 0), "Locked.java"));
        assert!(info.message.starts_with("Locked.java: "));
    }

    #[test]
    fn clean_file_does_not_build_a_source_backed_report() {
        let report = file_report(
            OutputFormat::Default,
            Path::new("Clean.java"),
            "class Clean {}",
            None,
            Vec::new(),
            None,
        );

        assert!(report.is_none());
    }

    /// With `--quiet`, only the default format keeps a copy of an unformatted file's
    /// source.
    #[test]
    fn an_unformatted_file_is_an_error_at_its_start() {
        let path = Path::new("A.java");
        let source = "class A { int value; }";
        for (reporter, kept) in [(OutputFormat::Default, source), (OutputFormat::Gitlab, "")] {
            let format = wrap_format_diagnostic(reporter, path, source, format_diagnostic());
            let warning = RobustaDiagnostic::warn("unused").with_label(Span::new(14, 19));
            let mut report = file_report(reporter, path, source, Some(format), vec![warning], None)
                .expect("a diagnostic is reportable");
            report.retain_diagnostics(|diagnostic| diagnostic.severity() == Some(Severity::Error));

            let [format] = report.diagnostics() else { panic!("one diagnostic") };
            let info = Info::new(format);
            assert_eq!((info.rule_id.as_deref(), info.severity), (Some("format"), Severity::Error));
            assert_eq!((info.start, info.end), (position(1, 1), position(1, 1)));
            assert!(info.filename.ends_with("A.java"), "{}", info.filename);
            let format_source = format.source_code().expect("a diagnostic names its file");
            assert_eq!(format_source.data(), kept.as_bytes());
        }
    }

    /// A preview whose fixes leave nothing still reports the file, so the run
    /// counts what the original held.
    #[test]
    fn a_preview_counts_what_the_original_found() {
        let report = |found| {
            file_report(
                OutputFormat::Default,
                Path::new("A.java"),
                "class A {}",
                None,
                Vec::new(),
                Some(found),
            )
        };

        let counted = report(vec![Severity::Warning]).expect("the original's findings are counted");

        assert!(counted.diagnostics().is_empty());
        assert!(counted.counted().eq([Severity::Warning]));
        assert!(report(Vec::new()).is_none());
    }
}
