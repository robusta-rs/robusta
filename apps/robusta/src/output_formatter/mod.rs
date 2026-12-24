use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use robusta_diagnostics::{
    DiagnosticService, Error, RobustaDiagnostic, Severity, reporter::DiagnosticReporter,
};
use robusta_linter::RuleTimingRecord;
use robusta_span::Span;
use rustc_hash::FxHashSet;

use crate::output::Output;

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
pub use self::diff::unified_diff;
pub use self::json::get_all_rules_json;

/// The code of [`format_diagnostic`], which no rule has.
const FORMAT_RULE_ID: &str = "format";

/// The diagnostic of an unformatted file, labelled at the start of the file.
pub fn format_diagnostic() -> RobustaDiagnostic {
    RobustaDiagnostic::error("file is not formatted; run `robusta format --fix`")
        .with_label(Span::empty(0))
        .with_error_code(FORMAT_RULE_ID)
}

/// An interface for the different report formats, which [`OutputFormatter`]
/// manages.
trait InternalFormatter {
    /// The list `lint --rules` prints.
    fn all_rules(&self, _enabled: &FxHashSet<&str>) -> Option<String> {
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

    pub fn all_rules(&self, enabled: &FxHashSet<&str>) -> Option<String> {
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

/// The stream a run's report goes to: stderr when stdout carries a preview or a
/// stdin fix, otherwise stdout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportStream {
    Stdout,
    Stderr,
}

impl ReportStream {
    pub fn write(self, out: &mut Output, text: &str) {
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

/// What a finished run did.
#[derive(Debug, Clone)]
pub struct ExecutionSummary {
    pub elapsed: Duration,
    pub files: usize,
    /// `None` when no file is linted or nested configs disagree on the count.
    pub rules: Option<usize>,
    pub threads: usize,
    /// `Some` only with `--debug=timings`.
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
    /// Whether a report may name a file by its URL. `gitlab` needs the file's
    /// path in the repository, and `sarif` encodes the path itself.
    pub const fn takes_url(self) -> bool {
        !matches!(self, Self::Gitlab | Self::Sarif)
    }

    pub fn wrap_diagnostics(
        self,
        display_path: &Path,
        source: &str,
        diagnostics: Vec<RobustaDiagnostic>,
    ) -> Vec<Error> {
        DiagnosticService::wrap_diagnostics(display_path, source, diagnostics, self.takes_url())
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

#[cfg(test)]
mod tests {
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

    /// Every accepted spelling is offered back on rejection.
    #[test]
    fn every_report_format_is_offered() {
        let rejected = "human".parse::<OutputFormat>().expect_err("`human` is not a reporter");
        for (name, _) in REPORT_FORMATS {
            assert!(rejected.contains(name), "`{name}` is missing from `{rejected}`");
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

    /// Advice is reported under a label of its own, though neither run total
    /// counts it.
    #[test]
    fn advice_has_its_own_label() {
        assert_eq!(severity_label(Severity::Advice), "advice");
    }
}

#[cfg(test)]
pub mod test_support {
    use std::path::Path;
    use std::sync::Arc;

    use robusta_diagnostics::{
        DiagnosticService, FileReport, RobustaDiagnostic, Severity,
        reporter::{DiagnosticReporter, DiagnosticResult, InfoPosition},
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
        let source = DiagnosticService::named_source(path, &line.repeat(LINES), false);
        let diagnostics = diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.with_source_code(Arc::clone(&source)))
            .collect();
        FileReport::new(diagnostics)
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

    pub fn position(line: usize, column: usize) -> InfoPosition {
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
        message: &'static str,
        line: usize,
        column: usize,
    ) -> RobustaDiagnostic {
        ranged_finding(rule, severity, message, position(line, column), position(line, column))
    }

    /// A finding covering a real region, for the formats that emit an end.
    pub(super) fn ranged_finding(
        rule: &'static str,
        severity: Severity,
        message: &'static str,
        start: InfoPosition,
        end: InfoPosition,
    ) -> RobustaDiagnostic {
        unpositioned_finding(rule, severity, message)
            .with_label(Span::new(offset(start), offset(end)))
    }

    pub(super) fn unpositioned_finding(
        rule: &'static str,
        severity: Severity,
        message: &'static str,
    ) -> RobustaDiagnostic {
        let diagnostic = RobustaDiagnostic::warn(message).with_severity(severity);
        if rule.is_empty() { diagnostic } else { diagnostic.with_error_code(rule) }
    }

    pub(super) fn finding_with_help(
        rule: &'static str,
        severity: Severity,
        message: &'static str,
        help: &'static str,
        line: usize,
        column: usize,
    ) -> RobustaDiagnostic {
        finding(rule, severity, message, line, column).with_help(help)
    }
}
