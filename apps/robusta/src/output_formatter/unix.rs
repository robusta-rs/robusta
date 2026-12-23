use robusta_diagnostics::{DiagnosticReporter, DiagnosticResult, FileReport, Info, Severity};

use super::{InternalFormatter, plural};

#[derive(Debug)]
pub(super) struct UnixOutputFormatter;

impl InternalFormatter for UnixOutputFormatter {
    fn get_diagnostic_reporter(&self) -> Box<dyn DiagnosticReporter> {
        Box::new(UnixReporter::default())
    }
}

#[derive(Default)]
struct UnixReporter {
    total: usize,
}

impl DiagnosticReporter for UnixReporter {
    fn finish(&mut self, _: &DiagnosticResult) -> Option<String> {
        match self.total {
            0 => None,
            total => Some(format!("\n{total} problem{}\n", plural(total))),
        }
    }

    fn render_errors(&mut self, report: FileReport) -> Option<String> {
        let mut out = String::new();
        for info in report.infos() {
            unix_finding(&mut out, &info);
            self.total += 1;
        }
        Some(out)
    }
}

fn unix_finding(out: &mut String, info: &Info) {
    let Info { start, filename, message, severity, rule_id, .. } = info;
    out.push_str(filename);
    out.push(':');
    out.push_str(&start.line.to_string());
    out.push(':');
    out.push_str(&start.column.to_string());
    out.push_str(": ");
    unix_escape_message(message, out);
    out.push_str(" [");
    out.push_str(match severity {
        Severity::Error => "Error",
        Severity::Warning => "Warning",
        Severity::Advice => "Advice",
    });
    if let Some(rule_id) = rule_id {
        out.push('/');
        out.push_str(rule_id);
    }
    out.push_str("]\n");
}

/// Keep every finding on one physical line so diagnostic text cannot forge
/// another Unix-format record.
fn unix_escape_message(value: &str, out: &mut String) {
    for ch in value.chars() {
        match ch {
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            _ => out.push(ch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::format_diagnostic;
    use super::super::test_support::{DEMO_RULE, RULELESS, finding, render, report_with};
    use super::*;

    #[test]
    fn emits_one_line_per_finding_and_pluralized_summary() {
        let report = report_with(
            "src/C.java",
            vec![
                format_diagnostic(),
                finding(DEMO_RULE, Severity::Warning, "Expected ':' but found ]\nnext", 2, 5),
                finding(RULELESS, Severity::Error, "bare", 4, 9),
            ],
        );
        insta::assert_snapshot!(render(UnixReporter::default(), vec![report]), @r"
        src/C.java:1:1: file is not formatted; run `robusta format --fix` [Error/format]
        src/C.java:2:5: Expected ':' but found ]\nnext [Warning/demo]
        src/C.java:4:9: bare [Error]

        3 problems
        ");
    }

    #[test]
    fn clean_report_is_empty_and_single_problem_is_singular() {
        let clean = report_with("src/Clean.java", Vec::new());
        assert_eq!(render(UnixReporter::default(), vec![clean]), "");

        let dirty = report_with("src/Dirty.java", vec![format_diagnostic()]);
        assert!(render(UnixReporter::default(), vec![dirty]).ends_with("\n1 problem\n"));
    }

    /// This format's total counts emitted records rather than severities, so
    /// advice joins it — unlike the run summary in `report.rs`, which counts
    /// only the two severities its closing line names.
    #[test]
    fn advice_prints_its_own_label_and_counts_as_an_emitted_record() {
        let report = report_with(
            "src/C.java",
            vec![finding(DEMO_RULE, Severity::Advice, "consider this", 2, 5)],
        );
        insta::assert_snapshot!(render(UnixReporter::default(), vec![report]), @r###"
        src/C.java:2:5: consider this [Advice/demo]

        1 problem
        "###);
    }
}
