use std::{fmt::Write, time::Duration};

use robusta_diagnostics::{
    Diagnostic, DiagnosticReporter, DiagnosticResult, FileReport, GraphicalReportHandler,
};
use robusta_linter::{RuleId, RuleTimingRecord, table::RuleTable};
use rustc_hash::FxHashSet;

use crate::output_formatter::{ExecutionSummary, InternalFormatter, StreamStyle, plural};

#[derive(Debug)]
pub(super) struct DefaultOutputFormatter {
    report: StreamStyle,
    /// The style of standard error, for a file the tool could not process.
    failure: StreamStyle,
}

impl DefaultOutputFormatter {
    pub(super) fn new(report: &StreamStyle, failure: &StreamStyle) -> Self {
        Self { report: report.clone(), failure: failure.clone() }
    }
}

impl InternalFormatter for DefaultOutputFormatter {
    // Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/apps/oxlint/src/output_formatter/default.rs
    fn all_rules(&self, enabled: &FxHashSet<RuleId>) -> Option<String> {
        let mut output = String::new();
        let table = RuleTable::default();
        for section in &table.sections {
            output.push_str(&section.render_markdown_table_cli(enabled));
            output.push('\n');
        }
        writeln!(output, "Default: {}", table.turned_on_by_default_count).unwrap();
        writeln!(output, "Total: {}", table.total).unwrap();
        Some(output)
    }

    fn execution_summary(&self, summary: &ExecutionSummary) -> Option<String> {
        let mut output = summary.format_execution_summary() + "\n";
        if let Some(timings) = summary.rule_timings.as_deref().filter(|timings| !timings.is_empty())
        {
            output.push('\n');
            output.push_str(&render_rule_timings(timings));
        }
        Some(output)
    }

    fn get_diagnostic_reporter(&self) -> Box<dyn DiagnosticReporter> {
        Box::new(DefaultReporter::new(&self.report, &self.failure))
    }
}

/// The per-rule timing table `--debug=timings` closes a run with.
///
/// Column widths are measured from the rows, so the table stays aligned
/// whatever the longest rule ID is, and the relative share is computed against
/// the measured total rather than the run's wall time: rules are one part of a
/// run, and a share of the whole would read as though they were all of it.
fn render_rule_timings(timings: &[RuleTimingRecord]) -> String {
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
    table
}

/// A duration in milliseconds, the unit the timing table reports.
fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// The streaming graphical reporter for human-readable diagnostics.
///
/// It renders each file's findings through the graphical report handler as
/// the file's output is written.
#[derive(Debug)]
struct DefaultReporter {
    handler: GraphicalReportHandler,
    /// Renders a file the tool could not process, which goes to standard error.
    failure_handler: GraphicalReportHandler,
}

impl DefaultReporter {
    /// A reporter styled for the report's stream and for standard error.
    fn new(report: &StreamStyle, failure: &StreamStyle) -> Self {
        let handler = |style: &StreamStyle| {
            GraphicalReportHandler::new().with_theme(style.theme.clone()).with_links(style.links)
        };
        Self { handler: handler(report), failure_handler: handler(failure) }
    }
}

impl DiagnosticReporter for DefaultReporter {
    fn finish(&mut self, result: &DiagnosticResult) -> Option<String> {
        Some(get_diagnostic_result_output(result))
    }

    fn render_errors(&mut self, report: FileReport) -> Option<String> {
        let handler = if report.is_failure() { &self.failure_handler } else { &self.handler };
        let mut rendered = String::new();
        handler
            .render_reports(
                &mut rendered,
                report
                    .diagnostics()
                    .iter()
                    .map(|diagnostic| diagnostic.as_ref() as &dyn Diagnostic),
            )
            .expect("rendering diagnostics to a string cannot fail");
        Some(rendered)
    }
}

// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/apps/oxlint/src/output_formatter/default.rs
/// The totals line, emitted even for a clean run, then the `--max-warnings`
/// verdict when the warnings exceed it. The blank line separates the totals
/// from the last rendered finding.
pub(super) fn get_diagnostic_result_output(result: &DiagnosticResult) -> String {
    let warnings = result.warnings_count();
    let errors = result.errors_count();
    let mut output = String::new();
    if warnings + errors > 0 {
        output.push('\n');
    }
    writeln!(
        output,
        "Found {warnings} warning{} and {errors} error{}.",
        plural(warnings),
        plural(errors)
    )
    .expect("writing to a String");
    if result.max_warnings_exceeded() {
        writeln!(output, "Exceeded maximum number of warnings. Found {warnings}.")
            .expect("writing to a String");
    }
    output
}

#[cfg(test)]
mod diagnostic_tests {
    use std::{path::Path, time::Duration};

    use robusta_diagnostics::{
        DiagnosticReporter, DiagnosticResult, DiagnosticService, FileReport, GraphicalTheme,
        RobustaDiagnostic, labeled_span, primary_labeled_span,
    };
    use robusta_linter::{RuleId, RuleTimingRecord};
    use robusta_span::Span;

    use super::{DefaultOutputFormatter, DefaultReporter};
    use crate::output_formatter::{ExecutionSummary, InternalFormatter, StreamStyle};

    const RULE: &str = "demo";

    fn plain() -> StreamStyle {
        StreamStyle { color: false, theme: GraphicalTheme::none(), links: false }
    }

    fn offset(source: &str, needle: &str) -> u32 {
        u32::try_from(source.find(needle).expect("test source should contain the span"))
            .expect("test source should fit in a u32 span")
    }

    /// A report of `diagnostic` in `Example.java`, whose text is `source`.
    fn report(source: &str, diagnostic: RobustaDiagnostic) -> FileReport {
        let path = Path::new("Example.java");
        let diagnostics = vec![diagnostic.with_error_code(RULE)];
        FileReport::new(path, DiagnosticService::wrap_diagnostics(path, source, diagnostics))
    }

    fn render(source: &str, span: Span) -> String {
        let diagnostic = RobustaDiagnostic::warning("demonstration finding", span);
        DefaultReporter::new(&plain(), &plain())
            .render_errors(report(source, diagnostic))
            .expect("report should render")
    }

    #[test]
    fn totals_pluralize_each_count_and_lead_with_a_blank_line_only_after_findings() {
        let mut reporter = DefaultReporter::new(&plain(), &plain());
        assert_eq!(
            reporter.finish(&DiagnosticResult::default()).as_deref(),
            Some("Found 0 warnings and 0 errors.\n")
        );
        assert_eq!(
            reporter.finish(&DiagnosticResult::new(1, 1, false)).as_deref(),
            Some("\nFound 1 warning and 1 error.\n")
        );
        assert_eq!(
            reporter.finish(&DiagnosticResult::new(6, 4, false)).as_deref(),
            Some("\nFound 6 warnings and 4 errors.\n")
        );
        assert_eq!(
            reporter.finish(&DiagnosticResult::new(2, 0, true)).as_deref(),
            Some(
                "\nFound 2 warnings and 0 errors.\nExceeded maximum number of warnings. Found 2.\n"
            )
        );
    }

    #[test]
    fn renders_multi_line_span() {
        let source = "class Example {\n    void call() {\n        first(\n            one,\n            two);\n    }\n}\n";
        let start = offset(source, "one");
        let end = offset(source, "two") + 3;

        insta::assert_snapshot!(render(source, Span::new(start, end)), @r###"

         ! demo: demonstration finding
          ,-[Example.java:4:13]
        3 |             first(
        4 | ,->             one,
        5 | `->             two);
        6 |         }
          `----
        "###);
    }

    #[test]
    fn renders_tabbed_source() {
        let source = "class Example {\n\tlong value = 10l;\n}\n";
        let start = offset(source, "10l");

        insta::assert_snapshot!(render(source, Span::new(start, start + 3)), @r###"

         ! demo: demonstration finding
          ,-[Example.java:2:15]
        1 | class Example {
        2 |     long value = 10l;
          :                  ^^^
        3 | }
          `----
        "###);
    }

    #[test]
    fn renders_wide_source_character() {
        let source = "class Example {\n    String value = \"文件\";\n}\n";
        let start = offset(source, "文件");

        insta::assert_snapshot!(render(source, Span::new(start, start + 6)), @r###"

         ! demo: demonstration finding
          ,-[Example.java:2:21]
        1 | class Example {
        2 |     String value = "文件";
          :                     ^^^^
        3 | }
          `----
        "###);
    }

    #[test]
    fn renders_multiple_labels_help_and_note_without_color() {
        let source = "public static final class Example {}\n";
        let public = Span::new(offset(source, "public"), offset(source, "public") + 6);
        let static_span = Span::new(offset(source, "static"), offset(source, "static") + 6);
        let diagnostic =
            RobustaDiagnostic::warning("demonstration finding", public.cover(static_span))
                .with_labels([
                    primary_labeled_span(static_span, "move this modifier"),
                    labeled_span(public, "before this modifier"),
                ])
                .with_help("Reorder the modifiers.")
                .with_note("Java uses a customary modifier order.");
        let rendered = DefaultReporter::new(&plain(), &plain())
            .render_errors(report(source, diagnostic))
            .expect("report should render");

        insta::assert_snapshot!(rendered, @r###"

         ! demo: demonstration finding
          ,-[Example.java:1:8]
        1 | public static final class Example {}
          : ^^^|^^ ^^^|^^
          :    |      `-- move this modifier
          :    `-- before this modifier
          `----
         help: Reorder the modifiers.
         note: Java uses a customary modifier order.
        "###);
    }

    /// A file the tool could not process goes to standard error, so it takes
    /// that stream's style while findings take the report's.
    #[test]
    fn styles_a_failure_for_standard_error() {
        let unicode =
            StreamStyle { color: false, theme: GraphicalTheme::unicode_nocolor(), links: false };
        let mut reporter = DefaultReporter::new(&unicode, &plain());
        let denied = || RobustaDiagnostic::error("denied", Span::empty(0)).with_labels([]);

        let failure =
            reporter.render_errors(report("", denied()).with_failure()).expect("failure renders");
        let finding = reporter.render_errors(report("", denied())).expect("finding renders");

        assert_eq!(failure, "\n  x demo: denied\n");
        assert_eq!(finding, "\n  × demo: denied\n");
    }

    #[test]
    fn links_the_rule_code_on_a_terminal() {
        let source = "class Example { long value = 10l; }\n";
        let span = Span::new(offset(source, "10l"), offset(source, "10l") + 3);
        let title = |links| {
            let diagnostic = RobustaDiagnostic::warning("demonstration finding", span)
                .with_url("https://robusta.rs/docs/guide/usage/linter/rules/demo");
            let style =
                StreamStyle { color: false, theme: GraphicalTheme::unicode_nocolor(), links };
            let rendered = DefaultReporter::new(&style, &plain())
                .render_errors(report(source, diagnostic))
                .expect("report should render");
            rendered.lines().nth(1).expect("report should have a title").to_owned()
        };

        assert_eq!(
            title(true),
            "  ⚠ \x1b]8;;https://robusta.rs/docs/guide/usage/linter/rules/demo\x1b\\demo\x1b]8;;\x1b\\: \
             demonstration finding"
        );
        assert_eq!(title(false), "  ⚠ demo: demonstration finding");
    }

    /// What the default format closes a run with.
    fn closing(summary: &ExecutionSummary) -> String {
        DefaultOutputFormatter::new(&plain(), &plain())
            .execution_summary(summary)
            .expect("the default format closes with the summary")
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

        insta::assert_snapshot!(closing(&summary), @r"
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
        insta::assert_snapshot!(closing(&summary), @"Finished in 5ms on 1 file with 0 rules using 1 threads.");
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

        insta::assert_snapshot!(closing(&summary), @r"
        Finished in 5ms on 1 file with 1 rules using 1 threads.

        Rule timings:
        Rule  Time (ms)  Relative  Calls
        ----  ---------  --------  -----
        idle      0.000      0.0%      0
        ");
    }
}
