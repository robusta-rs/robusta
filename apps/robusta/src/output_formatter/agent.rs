use std::fmt::Write as _;

use robusta_diagnostics::{
    Error, FileReport,
    reporter::{DiagnosticReporter, DiagnosticResult, Info},
};
use robusta_linter::table::RuleTable;
use rustc_hash::FxHashSet;

use super::{InternalFormatter, severity_label};

#[derive(Debug)]
pub(super) struct AgentOutputFormatter;

impl InternalFormatter for AgentOutputFormatter {
    // Adapted from https://github.com/oxc-project/oxc/blob/ee7d14d6c40d03b0f287bc66834bdf4ec95167ca/apps/oxlint/src/output_formatter/agent.rs
    /// List every registered rule under its category, marking the ones `enabled`
    /// holds.
    fn all_rules(&self, enabled: &FxHashSet<&str>) -> Option<String> {
        let table = RuleTable::default();
        let mut output = String::new();
        let _ = writeln!(output, "## Rules ({} total, {} enabled)", table.total, enabled.len());
        for section in &table.sections {
            let _ = writeln!(output, "## {}", section.category);
            for row in &section.rows {
                let mark = if enabled.contains(row.name) { "✅" } else { "" };
                let _ = writeln!(output, "{mark} {}", row.name);
            }
        }
        Some(output)
    }

    fn get_diagnostic_reporter(&self) -> Box<dyn DiagnosticReporter> {
        Box::new(AgentReporter)
    }
}

struct AgentReporter;

impl DiagnosticReporter for AgentReporter {
    fn finish(&mut self, _: &DiagnosticResult) -> Option<String> {
        None
    }

    fn render_errors(&mut self, report: FileReport) -> Option<String> {
        let mut out = String::new();
        for (diagnostic, info) in
            report.diagnostics().iter().zip(Info::from_diagnostics(report.diagnostics()))
        {
            agent_finding(&mut out, diagnostic, &info);
        }
        Some(out)
    }
}

/// This is the one format that reads an unresolved position as absence rather
/// than printing its zero coordinates.
fn agent_finding(out: &mut String, diagnostic: &Error, info: &Info) {
    let Info { start, filename, message, severity, rule_id, .. } = info;
    out.push_str(filename);
    if start.line != 0 {
        let _ = write!(out, ":{}:{}", start.line, start.column);
    }
    out.push_str(": ");
    out.push_str(severity_label(*severity));
    if let Some(rule_id) = rule_id {
        out.push(' ');
        out.push_str(rule_id);
    }
    out.push_str(": ");
    compact_message(message, out);
    if let Some(help) = diagnostic.help() {
        out.push_str(" help: ");
        compact_message(&help, out);
    }
    out.push('\n');
}

fn compact_message(message: &str, out: &mut String) {
    let mut first = true;
    for word in message.split_whitespace() {
        if !first {
            out.push(' ');
        }
        out.push_str(word);
        first = false;
    }
}

#[cfg(test)]
mod tests {
    use robusta_diagnostics::Severity;

    use super::super::format_diagnostic;
    use super::super::test_support::{
        DEMO_RULE, RULELESS, finding, finding_with_help, render, report_with, unpositioned_finding,
    };
    use super::*;

    #[test]
    fn renders_severities_rules_positions_and_compacted_messages() {
        let first = report_with(
            "src/First.java",
            vec![
                finding_with_help(
                    DEMO_RULE,
                    Severity::Warning,
                    "warning with\n  collapsed\twhitespace",
                    "replace it with\n something clearer",
                    2,
                    5,
                ),
                finding(RULELESS, Severity::Error, "Expected ':' but found ]", 4, 9),
            ],
        );
        let second = report_with(
            "src/Second.java",
            vec![unpositioned_finding(RULELESS, Severity::Error, "configuration\nfailed")],
        );

        insta::assert_snapshot!(render(AgentReporter, vec![first, second]), @r###"
        src/First.java:2:5: warning demo: warning with collapsed whitespace help: replace it with something clearer
        src/First.java:4:9: error: Expected ':' but found ]
        src/Second.java: error: configuration failed
        "###);
    }

    #[test]
    fn renders_formatting_only_findings_and_no_summary() {
        let report = report_with("src/Dirty.java", vec![format_diagnostic()]);
        insta::assert_snapshot!(render(AgentReporter, vec![report]), @"src/Dirty.java:1:1: error format: file is not formatted; run `robusta format --fix`");
    }

    #[test]
    fn clean_run_emits_nothing() {
        let report = report_with("src/Clean.java", Vec::new());
        assert_eq!(render(AgentReporter, vec![report]), "");
    }

    #[test]
    fn advice_renders_as_its_own_severity_word() {
        let report = report_with(
            "src/C.java",
            vec![finding(DEMO_RULE, Severity::Advice, "consider this", 2, 5)],
        );
        insta::assert_snapshot!(render(AgentReporter, vec![report]), @"src/C.java:2:5: advice demo: consider this");
    }
}
