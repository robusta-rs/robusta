use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use robusta_diagnostics::{
    DiagnosticReporter, DiagnosticService, Error, FileReport, RobustaDiagnostic, Severity,
};
use robusta_linter::{RuleId, RuleTimingRecord};
use robusta_span::Span;
use rustc_hash::FxHashSet;

use crate::baseline;
use crate::parallel::Sink;

mod agent;
mod azure_devops;
mod checkstyle;
mod color;
mod default;
mod diff;
mod github;
mod gitlab;
mod json;
mod junit;
mod sarif;
mod stylish;
mod unix;
mod xml_utils;

pub use self::color::{ColorChoice, ColorPolicy, StreamStyle};
pub use self::diff::print_unified_diff;
pub use self::json::get_all_rules_json;

/// The code of [`format_diagnostic`], which no rule has.
const FORMAT_RULE_ID: &str = "format";

/// The diagnostic of an unformatted file, labelled at the start of the file.
pub fn format_diagnostic() -> RobustaDiagnostic {
    RobustaDiagnostic::error("file is not formatted; run `robusta format --fix`", Span::empty(0))
        .with_error_code(FORMAT_RULE_ID)
}

/// An interface for the different report formats, which [`OutputFormatter`]
/// manages.
trait InternalFormatter {
    /// The list `lint --rules` prints.
    fn all_rules(&self, _enabled: &FxHashSet<RuleId>) -> Option<String> {
        None
    }

    /// What the format closes a run with, after its reporter's own output.
    fn execution_summary(&self, _summary: &ExecutionSummary) -> Option<String> {
        None
    }

    /// The reporter the run's diagnostic service renders through.
    fn get_diagnostic_reporter(&self) -> Box<dyn DiagnosticReporter>;
}

/// The report format selected by `--reporter`.
pub struct OutputFormatter {
    internal: Box<dyn InternalFormatter>,
}

impl OutputFormatter {
    /// A formatter styled for the report's stream and for standard error, where
    /// the default format draws a file the tool could not process.
    pub fn new(format: OutputFormat, report: &StreamStyle, failure: &StreamStyle) -> Self {
        Self { internal: Self::get_internal_formatter(format, report, failure) }
    }

    fn get_internal_formatter(
        format: OutputFormat,
        report: &StreamStyle,
        failure: &StreamStyle,
    ) -> Box<dyn InternalFormatter> {
        match format {
            OutputFormat::Default => {
                Box::new(default::DefaultOutputFormatter::new(report, failure))
            }
            OutputFormat::Json => Box::<json::JsonOutputFormatter>::default(),
            OutputFormat::Checkstyle => Box::new(checkstyle::CheckstyleOutputFormatter),
            OutputFormat::Github => Box::new(github::GithubOutputFormatter),
            OutputFormat::Gitlab => Box::new(gitlab::GitlabOutputFormatter),
            OutputFormat::AzureDevOps => Box::new(azure_devops::AzureDevOpsOutputFormatter),
            OutputFormat::Unix => Box::new(unix::UnixOutputFormatter),
            OutputFormat::Agent => Box::new(agent::AgentOutputFormatter),
            OutputFormat::Sarif => Box::new(sarif::SarifOutputFormatter),
            OutputFormat::Stylish => Box::new(stylish::StylishOutputFormatter::new(report)),
            OutputFormat::JUnit => Box::new(junit::JUnitOutputFormatter),
        }
    }

    pub fn all_rules(&self, enabled: &FxHashSet<RuleId>) -> Option<String> {
        self.internal.all_rules(enabled)
    }

    pub fn execution_summary(&self, summary: &ExecutionSummary) -> Option<String> {
        self.internal.execution_summary(summary)
    }

    pub fn get_diagnostic_reporter(&self) -> Box<dyn DiagnosticReporter> {
        self.internal.get_diagnostic_reporter()
    }
}

/// Pretty-print a serde document with the two-space indentation every machine
/// snapshot pins, plus the trailing newline a complete document ends with.
fn to_pretty_document(document: &impl serde::Serialize) -> String {
    let mut out = serde_json::to_string_pretty(document)
        .expect("report documents contain only serializable plain data");
    out.push('\n');
    out
}

fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Advice => "advice",
    }
}

/// The stream a run's report goes to. Stdout carries the product of a run: the
/// report, or the document a preview or a stdin fix produces, in which case the
/// report goes to stderr.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportStream {
    Stdout,
    Stderr,
}

impl ReportStream {
    pub fn write(self, out: &mut impl Sink, text: &str) {
        match self {
            Self::Stdout => out.stdout(text),
            Self::Stderr => out.stderr(text),
        }
    }

    pub const fn style(self, policy: &ColorPolicy) -> &StreamStyle {
        match self {
            Self::Stdout => policy.stdout(),
            Self::Stderr => policy.stderr(),
        }
    }

    pub const fn color(self, policy: &ColorPolicy) -> bool {
        self.style(policy).color
    }
}

/// What a finished run did, rendered as the line the default and
/// workflow-command reporters close a run with, and as numbers in the `json`
/// document.
///
/// The line reports the elapsed time, the file count, the rule count, and the
/// thread count, in that order, with the rules clause dropped when the run
/// resolved no rule set. `rules` is `None` for `format`, which runs none, and
/// for a nested-config run whose files did not all resolve the same rule set:
/// such a run reports no count rather than an arbitrary one.
///
/// `rule_timings` is the one clause that is not a single line. It is `Some`
/// only when `--debug=timings` collected measurements, and reaches only the
/// default report: a timing table is neither part of a machine format nor a
/// finding it could carry.
#[derive(Debug, Clone)]
pub struct ExecutionSummary {
    pub elapsed: Duration,
    pub files: usize,
    pub rules: Option<usize>,
    pub threads: usize,
    pub rule_timings: Option<Vec<RuleTimingRecord>>,
}

impl ExecutionSummary {
    /// The closing line, without the timing table.
    pub fn format_execution_summary(&self) -> String {
        let Self { elapsed, files, rules, threads, .. } = self;
        let time = format_elapsed(*elapsed);
        let files_plural = plural(*files);
        match rules {
            Some(rules) => format!(
                "Finished in {time} on {files} file{files_plural} with {rules} rules using {threads} threads."
            ),
            None => {
                format!("Finished in {time} on {files} file{files_plural} using {threads} threads.")
            }
        }
    }
}

/// The suffix English pluralizes a counted noun with for every count but one.
const fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// Whole milliseconds below a second, then seconds to one decimal place.
fn format_elapsed(elapsed: Duration) -> String {
    let milliseconds = elapsed.as_millis();
    if milliseconds < 1000 {
        format!("{milliseconds}ms")
    } else {
        format!("{:.1}s", elapsed.as_secs_f64())
    }
}

/// The report output selected by `--reporter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// Each diagnostic with its source, for a person.
    Default,
    /// oxlint's JSON: the diagnostics and the numbers of the run.
    Json,
    /// Checkstyle XML, consumable by Checkstyle-aware CI plugins.
    Checkstyle,
    /// GitHub Actions workflow commands, rendered as inline annotations.
    Github,
    /// GitLab Code Quality report JSON.
    Gitlab,
    /// Azure Pipelines logging commands, rendered as source annotations.
    AzureDevOps,
    /// ESLint-compatible, grep-friendly line output with a problem count.
    Unix,
    /// Compact one-line findings for automated coding agents.
    Agent,
    /// SARIF 2.1.0, consumable by code-scanning platforms.
    Sarif,
    /// ESLint's `stylish` layout: an aligned block per file, for a person.
    Stylish,
    /// JUnit XML, consumable by CI test-result readers.
    JUnit,
}

/// Every `--reporter` spelling, in the order help text and errors list them.
/// Parsing and the rejection message read the same table, so a format cannot be
/// accepted without being offered.
const REPORT_FORMATS: [(&str, OutputFormat); 11] = [
    ("default", OutputFormat::Default),
    ("json", OutputFormat::Json),
    ("checkstyle", OutputFormat::Checkstyle),
    ("github", OutputFormat::Github),
    ("gitlab", OutputFormat::Gitlab),
    ("azure-devops", OutputFormat::AzureDevOps),
    ("unix", OutputFormat::Unix),
    ("agent", OutputFormat::Agent),
    ("sarif", OutputFormat::Sarif),
    ("stylish", OutputFormat::Stylish),
    ("junit", OutputFormat::JUnit),
];

impl OutputFormat {
    /// Attach the display path to a file's [`format_diagnostic`], and the
    /// source where the format draws it.
    ///
    /// Only the default format draws source, and a label at the start of the
    /// file is placed without it. So a file whose only reported diagnostic is
    /// this one, `--quiet` having left out its warnings, keeps no copy of its
    /// source.
    pub fn wrap_format_diagnostic(
        self,
        display_path: &Path,
        source: &str,
        format: RobustaDiagnostic,
    ) -> Error {
        let source = if self == Self::Default { source } else { "" };
        format.with_source_code(DiagnosticService::named_source(display_path, source))
    }

    /// The spelling this format is selected with.
    pub fn name(self) -> &'static str {
        REPORT_FORMATS
            .iter()
            .find_map(|&(name, format)| (format == self).then_some(name))
            .expect("every report format has a spelling")
    }
}

impl FromStr for OutputFormat {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        REPORT_FORMATS
            .iter()
            .find_map(|&(name, format)| (name == value).then_some(format))
            .ok_or_else(|| format!("unknown reporter `{value}` (expected {})", offered_formats()))
    }
}

/// The accepted spellings as a sentence: comma-separated, with `or` before the
/// last one.
fn offered_formats() -> String {
    let mut offered = String::new();
    let last = REPORT_FORMATS.len() - 1;
    for (index, (name, _)) in REPORT_FORMATS.iter().enumerate() {
        if index > 0 {
            offered.push_str(", ");
        }
        if index == last {
            offered.push_str("or ");
        }
        offered.push_str(name);
    }
    offered
}

/// Build a report from a display path, the `format` diagnostic of an
/// unformatted file, and the file's other diagnostics.
///
/// `found`, in a preview, holds the severities of the original's diagnostics,
/// which the run counts in place of the `diagnostics` the preview leaves.
///
/// A file with nothing to count or report never crosses the reporter
/// boundary, and one without other diagnostics does so without `source`.
pub fn file_report(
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
        errors.extend(DiagnosticService::wrap_diagnostics(display_path, source, diagnostics));
    }
    let report = FileReport::new(display_path, errors);
    Some(match found {
        Some(found) => report.with_found(found),
        None => report,
    })
}

/// Build a report for source that parsing or semantic analysis rejected.
///
/// Such an error is reported like any rule result — same reporter, same
/// totals — but it belongs to no rule. It is positioned against the text that
/// was actually parsed, which is the transformed candidate rather than the
/// original once a fix, suppression, or prune has run.
pub fn rejected_source_report(
    display_path: &Path,
    source: &str,
    errors: &[RobustaDiagnostic],
) -> FileReport {
    let errors = DiagnosticService::wrap_diagnostics(display_path, source, errors.to_vec());
    FileReport::new(display_path, errors)
}

/// Build a report for a file the tool could not read, write, or transform.
///
/// The failure is about the file rather than a place in it, and the source is
/// unavailable, so the diagnostic has no label and the report no excerpt.
/// The path travels in the message as well as in the report, because the human
/// reporter has no source excerpt to head with it.
pub fn tool_failure_report(display_path: &Path, message: &str) -> FileReport {
    let diagnostic = unlabeled(message);
    let diagnostics = DiagnosticService::wrap_diagnostics(display_path, "", vec![diagnostic]);
    FileReport::new(display_path, diagnostics).with_failure()
}

/// Add the baseline allowances a file no longer needs to its `report`.
///
/// An allowance belongs to a file and a rule rather than to a place in the
/// file, so like a tool failure each diagnostic has no label and names the
/// path in its message.
pub fn with_stale_allowances(
    report: Option<FileReport>,
    record: &baseline::FileRecord,
) -> FileReport {
    let display_path = Path::new(&record.key);
    let diagnostics = record
        .stale
        .iter()
        .map(|stale| unlabeled(stale.message(&record.key)).with_error_code(stale.rule))
        .collect();
    let mut report = report.unwrap_or_else(|| FileReport::new(display_path, Vec::new()));
    report.add_diagnostics(DiagnosticService::wrap_diagnostics(display_path, "", diagnostics));
    report
}

/// An error about a whole file rather than a place in it.
fn unlabeled(message: impl Into<String>) -> RobustaDiagnostic {
    RobustaDiagnostic::error(message, Span::empty(0)).with_labels([])
}

#[cfg(test)]
mod tests {
    use robusta_diagnostics::Info;
    use robusta_span::Span;

    use super::test_support::position;
    use super::*;

    #[test]
    fn report_format_parses_known_values_and_rejects_others() {
        assert_eq!("json".parse(), Ok(OutputFormat::Json));
        assert_eq!("checkstyle".parse(), Ok(OutputFormat::Checkstyle));
        assert_eq!("github".parse(), Ok(OutputFormat::Github));
        assert_eq!("gitlab".parse(), Ok(OutputFormat::Gitlab));
        assert_eq!("azure-devops".parse(), Ok(OutputFormat::AzureDevOps));
        assert_eq!("unix".parse(), Ok(OutputFormat::Unix));
        assert_eq!("agent".parse(), Ok(OutputFormat::Agent));
        assert_eq!("sarif".parse(), Ok(OutputFormat::Sarif));
        assert_eq!("stylish".parse(), Ok(OutputFormat::Stylish));
        assert_eq!("junit".parse(), Ok(OutputFormat::JUnit));
        assert_eq!("default".parse(), Ok(OutputFormat::Default));
        assert!("human".parse::<OutputFormat>().is_err());
        assert!("Stylish".parse::<OutputFormat>().is_err());
    }

    /// Every accepted spelling is offered back on rejection, and every format
    /// can name itself for a message that has to identify one.
    #[test]
    fn every_report_format_is_offered_and_can_name_itself() {
        let rejected = "human".parse::<OutputFormat>().expect_err("`human` is not a reporter");
        for (name, format) in REPORT_FORMATS {
            assert!(rejected.contains(name), "`{name}` is missing from `{rejected}`");
            assert_eq!(format.name(), name);
        }
        assert!(rejected.ends_with("or junit)"), "{rejected}");
    }

    #[test]
    fn execution_summary_drops_the_rule_clause_and_pluralizes_the_file_count() {
        let summary = ExecutionSummary {
            elapsed: Duration::from_millis(5),
            files: 1,
            rules: Some(10),
            threads: 12,
            rule_timings: None,
        };
        assert_eq!(
            summary.format_execution_summary(),
            "Finished in 5ms on 1 file with 10 rules using 12 threads."
        );

        let unknown_rules = ExecutionSummary { files: 5, rules: None, ..summary };
        assert_eq!(
            unknown_rules.format_execution_summary(),
            "Finished in 5ms on 5 files using 12 threads."
        );
    }

    #[test]
    fn elapsed_time_switches_to_seconds_at_one_second() {
        assert_eq!(format_elapsed(Duration::from_millis(999)), "999ms");
        assert_eq!(format_elapsed(Duration::from_secs(1)), "1.0s");
        assert_eq!(format_elapsed(Duration::from_millis(1250)), "1.2s");
    }

    /// A parse error is positioned like a rule's diagnostic, but carries no
    /// rule identity.
    #[test]
    fn a_parse_failure_reports_positioned_ruleless_findings() {
        let source = "class Broken {\n    int ;\n}\n";
        let errors = vec![RobustaDiagnostic::error("expected a member name", Span::new(24, 24))];

        let report = rejected_source_report(Path::new("Broken.java"), source, &errors);

        assert!(!report.is_failure());
        let [error] = report.diagnostics() else { panic!("one error, one diagnostic") };
        let info = Info::new(error);
        assert_eq!((info.rule_id, info.start), (None, position(2, 10)));
        assert!(report.counted().eq([Severity::Error]));
    }

    /// Advice is reported under a label of its own, though neither run total
    /// counts it.
    #[test]
    fn advice_has_its_own_label() {
        assert_eq!(severity_label(Severity::Advice), "advice");
    }

    /// A tool-side failure names a file it never opened, so it has no position
    /// and no excerpt to point into.
    #[test]
    fn a_tool_failure_reports_one_positionless_finding() {
        let report =
            tool_failure_report(Path::new("Locked.java"), "Locked.java: Permission denied");

        assert!(report.is_failure());
        let [failure] = report.diagnostics() else { panic!("a tool failure is one diagnostic") };
        let info = Info::new(failure);
        assert_eq!((info.rule_id, info.severity), (None, Severity::Error));
        assert_eq!((info.start, info.filename.as_str()), (position(0, 0), "Locked.java"));
        assert!(info.message.starts_with("Locked.java: "));
    }

    #[test]
    fn clean_file_does_not_build_a_source_backed_report() {
        let report = file_report(Path::new("Clean.java"), "class Clean {}", None, Vec::new(), None);

        assert!(report.is_none());
    }

    /// The default format draws the source of an unformatted file. Any other
    /// keeps no copy of it, even where `--quiet` leaves out the warnings
    /// that point into it.
    #[test]
    fn an_unformatted_file_is_an_error_at_its_start() {
        let path = Path::new("A.java");
        let source = "class A { int value; }";
        for (reporter, kept) in [(OutputFormat::Default, source), (OutputFormat::Json, "")] {
            let format = reporter.wrap_format_diagnostic(path, source, format_diagnostic());
            let warning = RobustaDiagnostic::warning("unused", Span::new(14, 19));
            let mut report = file_report(path, source, Some(format), vec![warning], None)
                .expect("a diagnostic is reportable");
            report.retain_diagnostics(|diagnostic| diagnostic.severity() == Some(Severity::Error));

            let [format] = report.diagnostics() else { panic!("one diagnostic") };
            let info = Info::new(format);
            assert_eq!((info.rule_id.as_deref(), info.severity), (Some("format"), Severity::Error));
            assert_eq!((info.start, info.end), (position(1, 1), position(1, 1)));
            assert_eq!(info.filename, "A.java");
            let format_source = format.source_code().expect("a diagnostic names its file");
            assert_eq!(format_source.data(), kept.as_bytes());
        }
    }

    /// A preview whose fixes leave nothing still reports the file, so the run
    /// counts what the original held.
    #[test]
    fn a_preview_counts_what_the_original_found() {
        let report =
            |found| file_report(Path::new("A.java"), "class A {}", None, Vec::new(), Some(found));

        let counted = report(vec![Severity::Warning]).expect("the original's findings are counted");

        assert!(counted.diagnostics().is_empty());
        assert!(counted.counted().eq([Severity::Warning]));
        assert!(report(Vec::new()).is_none());
    }
}

#[cfg(test)]
mod test_support {
    use std::path::Path;
    use std::sync::Arc;

    use robusta_diagnostics::{
        DiagnosticReporter, DiagnosticResult, DiagnosticService, FileReport, InfoPosition,
        RobustaDiagnostic, Severity,
    };
    use robusta_span::Span;

    pub(super) const DEMO_RULE: &str = "demo";
    pub(super) const RULELESS: &str = "";
    pub(super) const UNDESCRIBED_RULE: &str = "undescribed";

    /// Every test file is this many lines of this many spaces, so a finding
    /// can point at any position the tests name.
    const LINES: usize = 16;
    const COLUMNS: usize = 32;

    /// A report whose diagnostics point into the shared test source.
    pub(super) fn report_with(path: &str, diagnostics: Vec<RobustaDiagnostic>) -> FileReport {
        let path = Path::new(path);
        let line = format!("{:COLUMNS$}\n", "");
        let source = DiagnosticService::named_source(path, &line.repeat(LINES));
        let diagnostics = diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.with_source_code(Arc::clone(&source)))
            .collect();
        FileReport::new(path, diagnostics)
    }

    /// What `reporter` writes for a run of these files.
    pub(super) fn render(
        mut reporter: impl DiagnosticReporter,
        reports: Vec<FileReport>,
    ) -> String {
        let mut output: String =
            reports.into_iter().filter_map(|report| reporter.render_errors(report)).collect();
        output.extend(reporter.finish(&DiagnosticResult::default()));
        output
    }

    pub(super) fn position(line: usize, column: usize) -> InfoPosition {
        InfoPosition { line, column }
    }

    fn offset(position: InfoPosition) -> u32 {
        assert!(position.line <= LINES && position.column <= COLUMNS + 1);
        u32::try_from((position.line - 1) * (COLUMNS + 1) + position.column - 1)
            .expect("the test source is small")
    }

    pub(super) fn finding(
        rule: &'static str,
        severity: Severity,
        message: &str,
        line: usize,
        column: usize,
    ) -> RobustaDiagnostic {
        ranged_finding(rule, severity, message, position(line, column), position(line, column))
    }

    /// A finding covering a real region, for the formats that emit an end.
    pub(super) fn ranged_finding(
        rule: &'static str,
        severity: Severity,
        message: &str,
        start: InfoPosition,
        end: InfoPosition,
    ) -> RobustaDiagnostic {
        let diagnostic = RobustaDiagnostic::warning(message, Span::new(offset(start), offset(end)))
            .with_severity(severity);
        if rule.is_empty() { diagnostic } else { diagnostic.with_error_code(rule) }
    }

    pub(super) fn unpositioned_finding(
        rule: &'static str,
        severity: Severity,
        message: &str,
    ) -> RobustaDiagnostic {
        finding(rule, severity, message, 1, 1).with_labels([])
    }

    pub(super) fn finding_with_help(
        rule: &'static str,
        severity: Severity,
        message: &str,
        help: &str,
        line: usize,
        column: usize,
    ) -> RobustaDiagnostic {
        finding(rule, severity, message, line, column).with_help(help)
    }
}
