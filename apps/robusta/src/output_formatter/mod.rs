use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use robusta_diagnostics::{
    DiagnosticReporter, DiagnosticResult, DiagnosticService, FileReport, Info, InfoPosition,
    RobustaDiagnostic, Severity,
};
use robusta_linter::{LintDiagnostic, RuleId, RuleTimingRecord};
use robusta_span::Span;
use rustc_hash::FxHashSet;

use crate::baseline;
use crate::parallel::Sink;

mod agent;
mod azure_devops;
mod checkstyle;
mod color;
mod default;
mod github;
mod gitlab;
mod json;
mod junit;
mod sarif;
mod stylish;
mod unix;
mod xml_utils;

pub use self::color::{ColorChoice, ColorPolicy, StreamStyle};
pub use self::default::DefaultReporter;
pub use self::json::get_all_rules_json;

/// Reserved rule identity for a "file is not formatted" finding in formats
/// that cannot express formatting state except as a rule result.
const FORMAT_RULE_ID: &str = "format";
const FORMAT_MESSAGE: &str = "file is not formatted; run `robusta format --fix`";

/// Where a synthesized formatting finding is placed. Formatting state belongs
/// to the whole file, and the first character is the one position every format
/// can address.
const FORMAT_POSITION: InfoPosition = InfoPosition { line: 1, column: 1 };

/// Everything one file contributes to a report, in document order: the
/// formatting finding when the file would be reformatted, then the file's
/// diagnostics. Producing the formatting finding here means no format can
/// silently omit it or any field the others emit.
fn file_infos(report: &FileReport) -> impl Iterator<Item = Info> + '_ {
    let formatting = report.would_reformat().then(|| Info {
        start: FORMAT_POSITION,
        end: FORMAT_POSITION,
        filename: report.path().to_owned(),
        message: FORMAT_MESSAGE.to_owned(),
        severity: Severity::Warning,
        rule_id: Some(FORMAT_RULE_ID.to_owned()),
        help: None,
    });
    formatting.into_iter().chain(report.diagnostics().iter().map(Info::new))
}

/// Every reportable item in the run, file by file.
fn run_infos<'report>(reports: &'report [&FileReport]) -> impl Iterator<Item = Info> + 'report {
    reports.iter().flat_map(|report| file_infos(report))
}

/// A report format that buffers the whole run into one document.
///
/// Most of these are machine formats, but the class is not "machine": what its
/// members share is that the run produces exactly one document, written when
/// the run ends. `stylish` is written for a person to read and belongs here all
/// the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BufferedFormat {
    /// Robusta-native JSON with a per-file `formatted` flag and diagnostics.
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

impl BufferedFormat {
    /// Whether the format writes CI workflow commands, lines a CI log shows as
    /// they are among the run's other output.
    const fn is_workflow_command(self) -> bool {
        matches!(self, Self::Github | Self::AzureDevOps)
    }
}

/// Buffering reporter for one selected report format.
pub struct BufferedReporter {
    format: BufferedFormat,
    checks_formatting: bool,
    /// The stream the document goes to.
    stream: ReportStream,
    color: bool,
    reports: Vec<FileReport>,
}

impl BufferedReporter {
    pub const fn new(
        format: BufferedFormat,
        checks_formatting: bool,
        stream: ReportStream,
        color: bool,
    ) -> Self {
        Self { format, checks_formatting, stream, color, reports: Vec::new() }
    }
}

impl DiagnosticReporter for BufferedReporter {
    /// The document. The workflow-command formats, whose lines a CI log shows
    /// as they are, close with the default reporter's totals; every other
    /// format carries its own totals inside the bytes a consumer parses.
    fn finish(&mut self, result: &DiagnosticResult) -> Option<String> {
        let mut output = render(self.format, &self.reports, self.checks_formatting, self.color);
        if self.format.is_workflow_command() {
            output.push_str(&default::get_diagnostic_result_output(result));
        }
        Some(output)
    }

    /// Keep the report for the document. A file the tool could not process
    /// is also reported on standard error as it happens, unless the document
    /// already goes there.
    fn render_errors(&mut self, report: FileReport) -> Option<String> {
        use std::fmt::Write;

        let failure = (report.is_failure() && self.stream == ReportStream::Stdout).then(|| {
            let mut lines = String::new();
            for failure in report.diagnostics() {
                writeln!(lines, "Error: {failure}").expect("writing to a String");
            }
            lines
        });
        self.reports.push(report);
        failure
    }
}

/// Render the buffered reports in the selected format.
///
/// `checks_formatting` distinguishes `check` / `format` (which report
/// formatting state) from `lint` (which does not), so summaries and synthetic
/// findings only mention formatting where it was actually inspected. `color`
/// reaches only the formats a person reads; a machine document is never
/// colored.
fn render(
    format: BufferedFormat,
    reports: &[FileReport],
    checks_formatting: bool,
    color: bool,
) -> String {
    let reported: Vec<&FileReport> = reports.iter().collect();
    match format {
        BufferedFormat::Json => json::render(&reported, checks_formatting),
        BufferedFormat::Checkstyle => checkstyle::render(&reported),
        BufferedFormat::Github => github::render(&reported),
        BufferedFormat::Gitlab => gitlab::render(&reported),
        BufferedFormat::AzureDevOps => azure_devops::render(&reported),
        BufferedFormat::Unix => unix::render(&reported),
        BufferedFormat::Agent => agent::render(&reported),
        BufferedFormat::Sarif => sarif::render(&reported),
        BufferedFormat::Stylish => stylish::render(&reported, color),
        BufferedFormat::JUnit => junit::render(&reported),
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
/// workflow-command reporters close a run with.
///
/// The line reports the elapsed time, the file count, the rule count, and the
/// thread count, in that order, with the rules clause dropped when the run
/// resolved no rule set. `rules` is `None` for `format`, which runs none, and
/// for a nested-config run whose files did not all resolve the same rule set:
/// such a run reports no count rather than an arbitrary one.
///
/// `rule_timings` is the one clause that is not a single line. It is `Some`
/// only when `--debug=timings` collected measurements, and reaches only the
/// streaming human reporter: the buffered formats write one document, and a
/// timing table is neither part of that document nor a finding it could carry.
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

    pub fn render(&self) -> String {
        let mut rendered = self.format_execution_summary();
        if let Some(timings) = self.rule_timings.as_deref().filter(|timings| !timings.is_empty()) {
            rendered.push_str("\n\n");
            rendered.push_str(&render_rule_timings(timings));
        }
        rendered
    }
}

/// The per-rule timing table `--debug=timings` closes a run with.
///
/// Column widths are measured from the rows, so the table stays aligned
/// whatever the longest rule ID is, and the relative share is computed against
/// the measured total rather than the run's wall time: rules are one part of a
/// run, and a share of the whole would read as though they were all of it.
fn render_rule_timings(timings: &[RuleTimingRecord]) -> String {
    use std::fmt::Write;

    const RULE: &str = "Rule";
    const TIME: &str = "Time (ms)";
    const RELATIVE: &str = "Relative";
    const CALLS: &str = "Calls";

    let rule_width =
        timings.iter().map(|record| record.rule.as_str().len()).max().unwrap_or(0).max(RULE.len());
    let calls_width = timings
        .iter()
        .map(|record| record.calls.to_string().len())
        .max()
        .unwrap_or(0)
        .max(CALLS.len());
    let total = timings.iter().map(|record| millis(record.duration)).sum::<f64>();

    let mut table = String::from("Rule timings:\n");
    let time_width = TIME.len();
    let relative_width = RELATIVE.len();
    writeln!(
        table,
        "{RULE:<rule_width$}  {TIME:>time_width$}  {RELATIVE:>relative_width$}  \
         {CALLS:>calls_width$}"
    )
    .expect("writing to a String");
    writeln!(
        table,
        "{:-<rule_width$}  {:-<time_width$}  {:-<relative_width$}  {:-<calls_width$}",
        "", "", "", "",
    )
    .expect("writing to a String");
    for record in timings {
        let elapsed = millis(record.duration);
        let relative = if total > 0.0 { elapsed / total * 100.0 } else { 0.0 };
        writeln!(
            table,
            "{:<rule_width$}  {elapsed:>time_width$.3}  {relative:>7.1}%  {:>calls_width$}",
            record.rule.as_str(),
            record.calls,
        )
        .expect("writing to a String");
    }
    // The caller's line writer supplies the final newline.
    table.pop();
    table
}

/// A duration in milliseconds, the unit the timing table reports.
fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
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
pub enum ReportFormat {
    /// Stream each diagnostic as its file is processed.
    Default,
    /// Buffer the whole run into one document.
    Buffered(BufferedFormat),
}

/// Every `--reporter` spelling, in the order help text and errors list them.
/// Parsing and the rejection message read the same table, so a format cannot be
/// accepted without being offered.
const REPORT_FORMATS: [(&str, ReportFormat); 11] = [
    ("default", ReportFormat::Default),
    ("json", ReportFormat::Buffered(BufferedFormat::Json)),
    ("checkstyle", ReportFormat::Buffered(BufferedFormat::Checkstyle)),
    ("github", ReportFormat::Buffered(BufferedFormat::Github)),
    ("gitlab", ReportFormat::Buffered(BufferedFormat::Gitlab)),
    ("azure-devops", ReportFormat::Buffered(BufferedFormat::AzureDevOps)),
    ("unix", ReportFormat::Buffered(BufferedFormat::Unix)),
    ("agent", ReportFormat::Buffered(BufferedFormat::Agent)),
    ("sarif", ReportFormat::Buffered(BufferedFormat::Sarif)),
    ("stylish", ReportFormat::Buffered(BufferedFormat::Stylish)),
    ("junit", ReportFormat::Buffered(BufferedFormat::JUnit)),
];

impl ReportFormat {
    pub fn all_rules(self, enabled: &FxHashSet<RuleId>) -> Option<String> {
        match self {
            Self::Default => Some(DefaultReporter::all_rules(enabled)),
            Self::Buffered(BufferedFormat::Json) => Some(json::get_all_rules_json()),
            Self::Buffered(BufferedFormat::Agent) => Some(agent::all_rules(enabled)),
            Self::Buffered(_) => None,
        }
    }

    /// What a run closes with after its totals: the execution summary, for the
    /// default and workflow-command formats.
    pub fn execution_summary(self, summary: &ExecutionSummary) -> Option<String> {
        match self {
            Self::Default => Some(format!("{}\n", summary.render())),
            Self::Buffered(format) if format.is_workflow_command() => {
                Some(format!("{}\n", summary.format_execution_summary()))
            }
            Self::Buffered(_) => None,
        }
    }

    /// The output of a run that processed no file: no diagnostic totals, only
    /// the execution summary or the `json` document.
    pub fn no_files_report(
        self,
        summary: &ExecutionSummary,
        checks_formatting: bool,
    ) -> Option<String> {
        match self {
            Self::Buffered(BufferedFormat::Json) => Some(json::render(&[], checks_formatting)),
            _ => self.execution_summary(summary),
        }
    }

    /// The buffered format, or `None` for streaming default output.
    pub const fn buffered(self) -> Option<BufferedFormat> {
        match self {
            ReportFormat::Default => None,
            ReportFormat::Buffered(format) => Some(format),
        }
    }

    /// The spelling this format is selected with.
    pub fn name(self) -> &'static str {
        REPORT_FORMATS
            .iter()
            .find_map(|&(name, format)| (format == self).then_some(name))
            .expect("every report format has a spelling")
    }
}

impl FromStr for ReportFormat {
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

/// Build a report from a display path, the file's lint diagnostics, and, for
/// a formatting-bearing scope, whether the file is already formatted.
///
/// `found`, in a preview whose fixes change the file, holds the original's
/// diagnostics, which the run counts in place of the `diagnostics` the fixes
/// leave.
///
/// A file with nothing to count or report never crosses the reporter
/// boundary, and a file that only needs formatting reports its path and status
/// without its source: deciding that before attaching the source avoids
/// copying source that no renderer can use.
pub fn file_report(
    display_path: &Path,
    source: &str,
    diagnostics: &[LintDiagnostic],
    found: Option<&[LintDiagnostic]>,
    formatted: Option<bool>,
) -> Option<FileReport> {
    let found = found.map(|found| {
        found.iter().map(|diagnostic| diagnostic.diagnostic().severity).collect::<Vec<_>>()
    });
    let counts_found = found.as_ref().is_some_and(|found| !found.is_empty());
    if diagnostics.is_empty() && !counts_found && formatted != Some(false) {
        return None;
    }

    let diagnostics = if diagnostics.is_empty() {
        Vec::new()
    } else {
        let diagnostics =
            diagnostics.iter().map(|diagnostic| diagnostic.diagnostic().clone()).collect();
        DiagnosticService::wrap_diagnostics(display_path, source, diagnostics)
    };
    let report = FileReport::new(display_path, formatted, diagnostics);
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
/// original once a fix, suppression, or prune has run. Formatting state is
/// unknown: the file never got far enough to be compared.
pub fn rejected_source_report(
    display_path: &Path,
    source: &str,
    errors: &[RobustaDiagnostic],
) -> FileReport {
    let errors = DiagnosticService::wrap_diagnostics(display_path, source, errors.to_vec());
    FileReport::new(display_path, None, errors)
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
    FileReport::new(display_path, None, diagnostics).with_failure()
}

/// Build a report for baseline allowances one file no longer needs.
///
/// An allowance belongs to a file and a rule rather than to a place in the
/// file, so like a tool failure each diagnostic has no label and names the
/// path in its message.
pub fn stale_allowance_report(display_path: &Path, stale: &[baseline::Stale]) -> FileReport {
    let diagnostics =
        stale.iter().map(|stale| unlabeled(stale.message()).with_error_code(stale.rule)).collect();
    let diagnostics = DiagnosticService::wrap_diagnostics(display_path, "", diagnostics);
    FileReport::new(display_path, None, diagnostics)
}

/// An error about a whole file rather than a place in it.
fn unlabeled(message: impl Into<String>) -> RobustaDiagnostic {
    RobustaDiagnostic::error(message, Span::empty(0)).with_labels([])
}

#[cfg(test)]
mod tests {
    use robusta_allocator::Allocator;
    use robusta_linter::{Linter, RuleConfiguration, RuleId, rules};
    use robusta_semantic::SemanticBuilder;
    use robusta_span::Span;

    use super::test_support::position;
    use super::*;

    #[test]
    fn report_format_parses_known_values_and_rejects_others() {
        assert_eq!("json".parse(), Ok(ReportFormat::Buffered(BufferedFormat::Json)));
        assert_eq!("checkstyle".parse(), Ok(ReportFormat::Buffered(BufferedFormat::Checkstyle)));
        assert_eq!("github".parse(), Ok(ReportFormat::Buffered(BufferedFormat::Github)));
        assert_eq!("gitlab".parse(), Ok(ReportFormat::Buffered(BufferedFormat::Gitlab)));
        assert_eq!("azure-devops".parse(), Ok(ReportFormat::Buffered(BufferedFormat::AzureDevOps)));
        assert_eq!("unix".parse(), Ok(ReportFormat::Buffered(BufferedFormat::Unix)));
        assert_eq!("agent".parse(), Ok(ReportFormat::Buffered(BufferedFormat::Agent)));
        assert_eq!("sarif".parse(), Ok(ReportFormat::Buffered(BufferedFormat::Sarif)));
        assert_eq!("stylish".parse(), Ok(ReportFormat::Buffered(BufferedFormat::Stylish)));
        assert_eq!("junit".parse(), Ok(ReportFormat::Buffered(BufferedFormat::JUnit)));
        assert_eq!("default".parse(), Ok(ReportFormat::Default));
        assert!("human".parse::<ReportFormat>().is_err());
        assert!("Stylish".parse::<ReportFormat>().is_err());
    }

    /// Every accepted spelling is offered back on rejection, and every format
    /// can name itself for a message that has to identify one.
    #[test]
    fn every_report_format_is_offered_and_can_name_itself() {
        let rejected = "human".parse::<ReportFormat>().expect_err("`human` is not a reporter");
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
        assert_eq!(summary.render(), "Finished in 5ms on 1 file with 10 rules using 12 threads.");

        let unknown_rules = ExecutionSummary { files: 5, rules: None, ..summary };
        assert_eq!(unknown_rules.render(), "Finished in 5ms on 5 files using 12 threads.");
    }

    fn timing(rule: &'static str, micros: u64, calls: u64) -> RuleTimingRecord {
        RuleTimingRecord { rule: RuleId::new(rule), duration: Duration::from_micros(micros), calls }
    }

    /// The table closes the same line the summary opens, is aligned to its own
    /// longest row, and states each rule's share of the measured total rather
    /// than of the run.
    #[test]
    fn the_timing_table_follows_the_summary_and_sizes_its_columns_to_its_rows() {
        let summary = ExecutionSummary {
            elapsed: Duration::from_millis(5),
            files: 2,
            rules: Some(2),
            threads: 4,
            rule_timings: Some(vec![
                timing("a-very-long-rule-name", 1500, 12_345),
                timing("short", 500, 7),
            ]),
        };

        insta::assert_snapshot!(summary.render(), @r"
        Finished in 5ms on 2 files with 2 rules using 4 threads.

        Rule timings:
        Rule                   Time (ms)  Relative  Calls
        ---------------------  ---------  --------  -----
        a-very-long-rule-name      1.500     75.0%  12345
        short                      0.500     25.0%      7
        ");
    }

    /// A run that measured nothing prints no table: an empty one would say the
    /// rules were free rather than that none ran.
    #[test]
    fn an_empty_timing_table_is_not_printed() {
        let summary = ExecutionSummary {
            elapsed: Duration::from_millis(5),
            files: 1,
            rules: Some(0),
            threads: 1,
            rule_timings: Some(Vec::new()),
        };
        assert_eq!(summary.render(), "Finished in 5ms on 1 file with 0 rules using 1 threads.");
    }

    /// Rules that were dispatched but measured below the clock's resolution
    /// still get a row, and the shares stay at zero rather than dividing by it.
    #[test]
    fn a_zero_duration_table_reports_zero_shares() {
        let summary = ExecutionSummary {
            elapsed: Duration::from_millis(5),
            files: 1,
            rules: Some(1),
            threads: 1,
            rule_timings: Some(vec![timing("idle", 0, 0)]),
        };

        insta::assert_snapshot!(summary.render(), @r"
        Finished in 5ms on 1 file with 1 rules using 1 threads.

        Rule timings:
        Rule  Time (ms)  Relative  Calls
        ----  ---------  --------  -----
        idle      0.000      0.0%      0
        ");
    }

    #[test]
    fn elapsed_time_switches_to_seconds_at_one_second() {
        assert_eq!(format_elapsed(Duration::from_millis(999)), "999ms");
        assert_eq!(format_elapsed(Duration::from_secs(1)), "1.0s");
        assert_eq!(format_elapsed(Duration::from_millis(1250)), "1.2s");
    }

    /// A parse error is positioned like a rule's diagnostic, but carries no
    /// rule identity and leaves formatting state unknown.
    #[test]
    fn a_parse_failure_reports_positioned_ruleless_findings() {
        let source = "class Broken {\n    int ;\n}\n";
        let errors = vec![RobustaDiagnostic::error("expected a member name", Span::new(24, 24))];

        let report = rejected_source_report(Path::new("Broken.java"), source, &errors);

        assert_eq!(report.formatted(), None);
        assert!(report.is_reportable());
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
        let report = file_report(Path::new("Clean.java"), "class Clean {}", &[], None, None);

        assert!(report.is_none());
    }

    /// A buffered report outlives its file until the run's document is
    /// rendered, so a formatting change without diagnostics keeps no copy of
    /// the source. A diagnostic holds the source it points into.
    #[test]
    fn only_diagnostics_keep_the_source() {
        let source = "class A { long value = 10l; }";
        let warnings = lint_warnings(source);
        assert_eq!(warnings.len(), 1);

        let report = file_report(Path::new("A.java"), source, &[], None, Some(false))
            .expect("a formatting change is reportable");
        assert_eq!(report.path(), "A.java");
        assert!(report.would_reformat());
        assert!(report.diagnostics().is_empty());

        let report = file_report(Path::new("A.java"), source, &warnings, None, Some(false))
            .expect("a diagnostic is reportable");
        let [warning] = report.diagnostics() else { panic!("one warning, one diagnostic") };
        let info = Info::new(warning);
        assert_eq!(
            (info.rule_id.as_deref(), info.start),
            (Some("uppercase-long-suffix"), position(1, 26))
        );
        let warning_source = warning.source_code().expect("a diagnostic carries its source");
        assert_eq!(warning_source.data(), source.as_bytes());
    }

    /// A preview whose fixes leave nothing still reports the file, so the run
    /// counts what the original held.
    #[test]
    fn a_preview_counts_what_the_original_found() {
        let source = "class A { long value = 10l; }";
        let warnings = lint_warnings(source);

        let report = file_report(Path::new("A.java"), source, &[], Some(&warnings), None)
            .expect("the original's findings are counted");

        assert!(report.diagnostics().is_empty());
        assert!(report.counted().eq([Severity::Warning]));
        assert!(file_report(Path::new("A.java"), source, &[], Some(&[]), None).is_none());
    }

    fn lint_warnings(source: &str) -> Vec<LintDiagnostic> {
        let allocator = Allocator::new();
        let parsed = robusta_parser::parse(&allocator, source);
        let semantic = SemanticBuilder::new().build(&parsed.unit).semantic;
        Linter::new([RuleConfiguration::new(&rules::UPPERCASE_LONG_SUFFIX, Severity::Warning)])
            .lint(&semantic)
    }
}

#[cfg(test)]
mod test_support {
    use std::path::Path;
    use std::sync::Arc;

    use robusta_diagnostics::{
        DiagnosticService, FileReport, InfoPosition, RobustaDiagnostic, Severity,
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
    pub(super) fn report_with(
        path: &str,
        formatted: Option<bool>,
        diagnostics: Vec<RobustaDiagnostic>,
    ) -> FileReport {
        let path = Path::new(path);
        let line = format!("{:COLUMNS$}\n", "");
        let source = DiagnosticService::named_source(path, &line.repeat(LINES));
        let diagnostics = diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.with_source_code(Arc::clone(&source)))
            .collect();
        FileReport::new(path, formatted, diagnostics)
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
