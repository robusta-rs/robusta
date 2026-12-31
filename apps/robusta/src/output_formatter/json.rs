// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/apps/oxlint/src/output_formatter/json.rs

use std::cell::RefCell;
use std::rc::Rc;

use robusta_diagnostics::{
    FileReport, JSONReportHandler,
    reporter::{DiagnosticReporter, DiagnosticResult},
};
use robusta_linter::table::RuleTable;
use rustc_hash::FxHashSet;
use serde::Serialize;

use super::{ExecutionSummary, InternalFormatter, to_pretty_document};

/// Return the metadata for all registered rules as JSON for the website, sorted by name.
pub fn get_all_rules_json() -> String {
    rules_json(true)
}

/// The website lists each rule's version, and `lint --rules` does not.
fn rules_json(with_version: bool) -> String {
    #[derive(Serialize)]
    struct RuleData {
        value: &'static str,
        category: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        version: Option<&'static str>,
        fix: &'static str,
        default: bool,
    }

    let mut rules: Vec<_> = RuleTable::default()
        .into_rows()
        .map(|rule| RuleData {
            value: rule.name,
            category: rule.category.as_str(),
            version: with_version.then_some(rule.version),
            fix: rule.autofix.as_str(),
            default: rule.turned_on_by_default,
        })
        .collect();
    rules.sort_unstable_by_key(|rule| rule.value);
    to_pretty_document(&rules)
}

#[derive(Debug, Default)]
pub(super) struct JsonOutputFormatter {
    reporter: JsonReporter,
}

impl InternalFormatter for JsonOutputFormatter {
    fn all_rules(&self, _enabled: &FxHashSet<&str>) -> Option<String> {
        Some(rules_json(false))
    }

    /// The run's document around its diagnostics.
    fn execution_summary(&self, summary: &ExecutionSummary) -> Option<String> {
        let diagnostics = self.reporter.render();
        let number_of_rules = summary.rules.map_or("null".to_string(), |rules| rules.to_string());
        let start_time = summary.elapsed.as_secs_f64();

        Some(format!(
            r#"{{ "diagnostics": {diagnostics},
              "number_of_files": {},
              "number_of_rules": {number_of_rules},
              "threads_count": {},
              "start_time": {start_time}
            }}
            "#,
            summary.files, summary.threads,
        ))
    }

    fn get_diagnostic_reporter(&self) -> Box<dyn DiagnosticReporter> {
        Box::new(self.reporter.clone())
    }
}

/// Holds the run's reports, since the document is written whole.
#[derive(Clone, Debug, Default)]
struct JsonReporter(Rc<RefCell<Vec<FileReport>>>);

impl JsonReporter {
    fn render(&self) -> String {
        let reports = self.0.borrow();
        let handler = JSONReportHandler::new();
        let mut scanner = None;
        let mut output = String::from("[");
        for (index, diagnostic) in reports.iter().flat_map(FileReport::diagnostics).enumerate() {
            if index > 0 {
                output.push_str(",\n");
            }
            handler
                .render_report(&mut output, diagnostic.as_ref(), &mut scanner)
                .expect("writing to a String");
        }
        output.push(']');
        output
    }
}

impl DiagnosticReporter for JsonReporter {
    fn finish(&mut self, _: &DiagnosticResult) -> Option<String> {
        None
    }

    fn render_errors(&mut self, report: FileReport) -> Option<String> {
        self.0.borrow_mut().push(report);
        None
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use robusta_diagnostics::Severity;

    use super::super::format_diagnostic;
    use super::super::test_support::{DEMO_RULE, finding, report_with};
    use super::*;

    #[test]
    fn an_unformatted_file_is_a_format_finding_before_its_diagnostics() {
        let unformatted = report_with(
            "src/C.java",
            vec![format_diagnostic(), finding(DEMO_RULE, Severity::Warning, "msg", 2, 5)],
        );
        let formatted =
            report_with("src/D.java", vec![finding(DEMO_RULE, Severity::Error, "boom", 1, 1)]);

        let mut reporter = JsonReporter::default();
        reporter.render_errors(unformatted);
        reporter.render_errors(formatted);
        insta::assert_snapshot!(reporter.render(), @r#"
        [{"message": "file is not formatted; run `robusta format --fix`","code": "format","severity": "error","filename": "src/C.java","labels": [{"span": {"offset": 0,"length": 0,"line": 1,"column": 1}}]},
        {"message": "msg","code": "demo","severity": "warning","filename": "src/C.java","labels": [{"span": {"offset": 37,"length": 0,"line": 2,"column": 5}}]},
        {"message": "boom","code": "demo","severity": "error","filename": "src/D.java","labels": [{"span": {"offset": 0,"length": 0,"line": 1,"column": 1}}]}]
        "#);
    }

    #[test]
    fn the_document_holds_the_runs_numbers() {
        let formatter = JsonOutputFormatter::default();
        let summary = ExecutionSummary {
            elapsed: Duration::from_millis(1500),
            files: 3,
            rules: Some(10),
            threads: 4,
            rule_timings: None,
        };

        let document = formatter.execution_summary(&summary).expect("the json document");
        insta::assert_snapshot!(document, @r#"
        { "diagnostics": [],
                      "number_of_files": 3,
                      "number_of_rules": 10,
                      "threads_count": 4,
                      "start_time": 1.5
                    }
        "#);

        let no_files = ExecutionSummary { files: 0, rules: None, ..summary };
        let document = formatter.execution_summary(&no_files).expect("the json document");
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
