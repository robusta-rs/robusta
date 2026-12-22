use serde::Serialize;

use robusta_diagnostics::{Diagnostic, FileReport, JSONReportHandler};
use robusta_linter::table::RuleTable;

use super::{ExecutionSummary, format_finding, to_pretty_document};

/// Return the metadata for all registered rules as JSON, sorted by name.
pub fn get_all_rules_json() -> String {
    #[derive(Serialize)]
    struct RuleData {
        value: &'static str,
        category: &'static str,
        fix: &'static str,
        default: bool,
    }

    let mut rules: Vec<_> = RuleTable::default()
        .into_rows()
        .map(|rule| RuleData {
            value: rule.name,
            category: rule.category.as_str(),
            fix: rule.autofix.as_str(),
            default: rule.turned_on_by_default,
        })
        .collect();
    rules.sort_unstable_by_key(|rule| rule.value);
    to_pretty_document(&rules)
}

/// Every diagnostic of the run as a JSON array, an unformatted file's `format`
/// finding first among its own.
pub(super) fn render(reports: &[&FileReport]) -> String {
    let formatting: Vec<_> = reports.iter().map(|report| format_finding(report)).collect();
    let diagnostics = reports
        .iter()
        .zip(&formatting)
        .flat_map(|(report, formatting)| formatting.iter().chain(report.diagnostics()))
        .map(|diagnostic| diagnostic.as_ref() as &dyn Diagnostic);
    let mut output = String::new();
    JSONReportHandler::new().render_reports(&mut output, diagnostics).expect("writing to a String");
    output
}

// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/apps/oxlint/src/output_formatter/json.rs
/// The run's document around `diagnostics`, the array [`render`] writes, or
/// `None` for a run that processed no file.
pub(super) fn render_document(diagnostics: Option<&str>, summary: &ExecutionSummary) -> String {
    let diagnostics = diagnostics.unwrap_or("[]");
    let number_of_rules = summary.rules.map_or("null".to_string(), |rules| rules.to_string());
    let start_time = summary.elapsed.as_secs_f64();

    format!(
        r#"{{ "diagnostics": {diagnostics},
              "number_of_files": {},
              "number_of_rules": {number_of_rules},
              "threads_count": {},
              "start_time": {start_time}
            }}
            "#,
        summary.files, summary.threads,
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use robusta_diagnostics::{DiagnosticService, Severity};

    use super::super::test_support::{DEMO_RULE, finding, report_with};
    use super::super::{BufferedFormat, BufferedReporter, ReportFormat, ReportStream};
    use super::*;

    #[test]
    fn an_unformatted_file_is_a_format_finding_before_its_diagnostics() {
        let unformatted = report_with(
            "src/C.java",
            true,
            vec![finding(DEMO_RULE, Severity::Warning, "msg", 2, 5)],
        );
        let formatted = report_with(
            "src/D.java",
            false,
            vec![finding(DEMO_RULE, Severity::Error, "boom", 1, 1)],
        );

        insta::assert_snapshot!(render(&[&unformatted, &formatted]), @r#"
        [{"message": "file is not formatted; run `robusta format --fix`","code": "format","severity": "warning","filename": "src/C.java","labels": [{"span": {"offset": 0,"length": 0,"line": 1,"column": 1}}]},
        {"message": "msg","code": "demo","severity": "warning","filename": "src/C.java","labels": [{"span": {"offset": 37,"length": 0,"line": 2,"column": 5}}]},
        {"message": "boom","code": "demo","severity": "error","filename": "src/D.java","labels": [{"span": {"offset": 0,"length": 0,"line": 1,"column": 1}}]}]
        "#);
    }

    #[test]
    fn the_document_holds_the_runs_numbers() {
        let reporter = BufferedReporter::new(BufferedFormat::Json, ReportStream::Stdout, false);
        let mut service = DiagnosticService::new(Box::new(reporter));
        service.report(report_with("src/Clean.java", false, Vec::new()));
        let (_, finished) = service.finish();
        let summary = ExecutionSummary {
            elapsed: Duration::from_millis(1500),
            files: 3,
            rules: Some(10),
            threads: 4,
            rule_timings: None,
        };
        let format = ReportFormat::Buffered(BufferedFormat::Json);

        let document = format.closing_output(finished, &summary).expect("the json document");
        insta::assert_snapshot!(document, @r#"
        { "diagnostics": [],
                      "number_of_files": 3,
                      "number_of_rules": 10,
                      "threads_count": 4,
                      "start_time": 1.5
                    }
        "#);

        let no_files = ExecutionSummary { files: 0, rules: None, ..summary };
        let document = format.closing_output(None, &no_files).expect("the json document");
        insta::assert_snapshot!(document, @r#"
        { "diagnostics": [],
                      "number_of_files": 0,
                      "number_of_rules": null,
                      "threads_count": 4,
                      "start_time": 1.5
                    }
        "#);
    }
}
