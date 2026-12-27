use std::borrow::Cow;
use std::fmt;
use std::io;
use std::path::Path;

use robusta_allocator::{Allocator, AllocatorPool};
use robusta_diagnostics::{DiagnosticService, Error, FileReport, RobustaDiagnostic, Severity};
use robusta_formatter::Options;
use robusta_linter::{FixKind, LintDiagnostic, LintOptions, Linter, RuleTimingStore, apply_fixes};
use robusta_parser::{ParserReturn, Source};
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

struct ProcessedFile<'a> {
    original: &'a str,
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
    // Holds the file's source and its first tree.
    let allocator = run.allocator_pool.get();
    let mut processed = process_file(file, run, &allocator)?;
    let changed = processed.candidate != processed.original;
    if execution.is_write() && run.stdin.is_none() && changed {
        std::fs::write(&file.path, processed.candidate.as_ref())
            .map_err(|error| FileFailure::tool(&file.display_path, &error))?;
    }
    // Filter after fixing, so an allowance never blocks a fix. A file the run
    // does not lint says nothing about its allowances.
    let baseline = run
        .baseline
        .filter(|_| file.linter().is_some())
        .and_then(|baseline| baseline.apply(&file.path, &mut processed.diagnostics));

    let report = processed_report(file, run, &processed);
    let output = processed_output(file, run, processed, changed);
    Ok(FileOutcome { output, report, fault: None, baseline })
}

/// Report a file's diagnostics. A preview reports what the run without it would.
fn processed_report(
    file: &SelectedFile,
    run: &FileRun<'_>,
    processed: &ProcessedFile<'_>,
) -> Option<FileReport> {
    let is_write = run.execution.is_write();
    let source = if is_write { &processed.candidate } else { processed.original };
    let format = (processed.unformatted && !is_write).then(output_formatter::format_diagnostic);
    // With the default reporter, the diff or path a preview writes stands for
    // the `format` diagnostic, which still counts.
    let lists_format =
        run.execution.preview_output().is_none() || run.reporter != OutputFormat::Default;
    let (format, unlisted) =
        if lists_format { (format, None) } else { (None, format.map(|format| format.severity)) };
    let format = format
        .map(|format| wrap_format_diagnostic(run.reporter, &file.display_path, source, format));
    let lint = processed.diagnostics.iter().map(LintDiagnostic::diagnostic).cloned().collect();
    file_report(run.reporter, &file.display_path, source, format, lint, unlisted)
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
/// `unlisted` is the severity of a `format` diagnostic to count but not list.
fn file_report(
    reporter: OutputFormat,
    display_path: &Path,
    source: &str,
    format: Option<Error>,
    diagnostics: Vec<RobustaDiagnostic>,
    unlisted: Option<Severity>,
) -> Option<FileReport> {
    if format.is_none() && diagnostics.is_empty() && unlisted.is_none() {
        return None;
    }

    let mut errors = Vec::from_iter(format);
    if !diagnostics.is_empty() {
        errors.extend(reporter.wrap_diagnostics(display_path, source, diagnostics));
    }
    let report = FileReport::new(errors);
    Some(match unlisted {
        Some(unlisted) => report.with_unlisted(unlisted),
        None => report,
    })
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
    // Every file under `format`, and a file `check` formats but does not lint.
    let (Execution::Check(fix, _) | Execution::Lint(fix, _), Some(linter)) =
        (run.execution, file.linter())
    else {
        let options = file.format_options().expect("selection drops a file no tool processes");
        let candidate = format_source(source, options)?;
        return Ok(ProcessedFile {
            unformatted: candidate != original,
            original,
            candidate: Cow::Owned(candidate),
            diagnostics: Vec::new(),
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
            let Analysis { formatted, diagnostics } = analyze_source(source, options, pass)?;
            (diagnostics, Some(formatted))
        }
        None => (lint_source(source, pass)?, None),
    };
    let unformatted = formatted.as_ref().is_some_and(|formatted| *formatted != original);
    let fixed = match fix {
        FixExecution::Verify => None,
        FixExecution::Preview { fix_kind, .. } | FixExecution::Write { fix_kind } => {
            transform_lint_source(&file.display_path, original, &found, pass, fix_kind)?
        }
    };
    let formatted = match (&fixed, options) {
        (Some(fixed), Some(options)) => {
            let allocator = pass.allocator_pool.get();
            Some(format_source(Source::from_str(&fixed.code, &allocator), options)?)
        }
        _ => formatted,
    };
    let (candidate, diagnostics) = if run.execution.is_write() {
        let fixed =
            fixed.unwrap_or_else(|| Fixed { code: original.to_owned(), diagnostics: found });
        let Fixed { code, diagnostics } = match formatted {
            Some(formatted) => relint_formatted_source(fixed, formatted, pass)?,
            None => fixed,
        };
        (Cow::Owned(code), diagnostics)
    } else {
        let candidate = formatted.or_else(|| fixed.map(|fixed| fixed.code));
        (candidate.map_or(Cow::Borrowed(original), Cow::Owned), found)
    };
    Ok(ProcessedFile { original, candidate, diagnostics, unformatted })
}

/// What a processed file leaves for standard output.
fn processed_output(
    file: &SelectedFile,
    run: &FileRun<'_>,
    processed: ProcessedFile<'_>,
    changed: bool,
) -> String {
    match run.execution.preview_output() {
        Some(PreviewOutput::Diff) if changed => output_formatter::unified_diff(
            &file.display_path,
            processed.original,
            &processed.candidate,
            ReportStream::Stdout.color(&run.color),
        ),
        Some(PreviewOutput::ListDifferent) if changed => {
            format!("{}\n", file.display_path.display())
        }
        // A stdin document goes to stdout even when unchanged.
        None if run.stdin.is_some() && run.execution.is_write() => processed.candidate.into_owned(),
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
}

/// Apply the fixes of `found`, the diagnostics of `source`, then lint and fix
/// the result again until a pass changes nothing or [`MAX_FIX_PASSES`] passes
/// ran, so a fix that was skipped or that another fix exposed applies in the
/// same run. `None` means that no fix changed `source`.
fn transform_lint_source(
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
        let fixed = apply_fixes(code, diagnostics, fix_kind)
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

/// Replace a fixed source with its `formatted` form, linted again where
/// formatting changed it.
fn relint_formatted_source(
    fixed: Fixed,
    formatted: String,
    pass: LintPass<'_>,
) -> Result<Fixed, FileFailure> {
    if formatted == fixed.code {
        return Ok(fixed);
    }
    let diagnostics = if pass.is_empty() { Vec::new() } else { lint_text(&formatted, pass)? };
    Ok(Fixed { code: formatted, diagnostics })
}

struct Analysis {
    formatted: String,
    diagnostics: Vec<LintDiagnostic>,
}

fn analyze_source(
    source: Source<'_>,
    options: &Options,
    pass: LintPass<'_>,
) -> Result<Analysis, FileFailure> {
    let allocator = source.allocator();
    let result = parse_source(source)?;
    let diagnostics = if pass.is_empty() { Vec::new() } else { pass.run(&result)? };
    Ok(Analysis { formatted: format_parsed(allocator, &result, options), diagnostics })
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
    fn run(self, result: &ParserReturn<'_>) -> Result<Vec<LintDiagnostic>, FileFailure> {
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

fn lint_source(source: Source<'_>, pass: LintPass<'_>) -> Result<Vec<LintDiagnostic>, FileFailure> {
    pass.run(&parse_source(source)?)
}

/// Lint a text that fixing or formatting produced, in an arena of its own.
fn lint_text(text: &str, pass: LintPass<'_>) -> Result<Vec<LintDiagnostic>, FileFailure> {
    let allocator = pass.allocator_pool.get();
    lint_source(Source::from_str(text, &allocator), pass)
}

#[cfg(test)]
mod tests {
    use robusta_diagnostics::reporter::Info;
    use robusta_span::Span;

    use crate::output_formatter::{format_diagnostic, test_support::position};

    use super::*;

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

    /// A file whose only diagnostic the default format leaves to the preview
    /// still has a report, so the run counts it.
    #[test]
    fn an_unlisted_format_diagnostic_is_counted() {
        let path = Path::new("A.java");
        let unlisted = Some(Severity::Error);
        let report =
            file_report(OutputFormat::Default, path, "class  A {}", None, Vec::new(), unlisted)
                .expect("an unlisted diagnostic is counted");

        assert!(report.diagnostics().is_empty());
        assert!(report.counted().eq([Severity::Error]));
    }
}
