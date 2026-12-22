use serde::Serialize;

use robusta_diagnostics::{FileReport, Info};
use robusta_linter::table::RuleTable;

use super::{severity_label, to_pretty_document};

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

#[derive(Serialize)]
struct JsonDocument {
    files: Vec<JsonFile>,
    summary: JsonSummary,
}

#[derive(Serialize)]
struct JsonFile {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    formatted: Option<bool>,
    diagnostics: Vec<JsonDiagnostic>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JsonDiagnostic {
    rule_id: String,
    severity: &'static str,
    message: String,
    line: usize,
    column: usize,
}

#[derive(Serialize)]
struct JsonSummary {
    diagnostics: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    unformatted: Option<usize>,
}

pub(super) fn render(reports: &[&FileReport], checks_formatting: bool) -> String {
    let files = reports
        .iter()
        .map(|report| JsonFile {
            path: report.path().to_owned(),
            // A file the run could not process has no formatting state, so the
            // field is omitted rather than claiming the file was in order.
            formatted: checks_formatting.then(|| report.formatted()).flatten(),
            diagnostics: report
                .diagnostics()
                .iter()
                .map(|diagnostic| {
                    let Info { start, message, severity, rule_id, .. } = Info::new(diagnostic);
                    JsonDiagnostic {
                        rule_id: rule_id.unwrap_or_default(),
                        severity: severity_label(severity),
                        message,
                        line: start.line,
                        column: start.column,
                    }
                })
                .collect(),
        })
        .collect();

    let diagnostics: usize = reports.iter().map(|report| report.diagnostics().len()).sum();
    let unformatted =
        checks_formatting.then(|| reports.iter().filter(|report| report.would_reformat()).count());

    to_pretty_document(&JsonDocument { files, summary: JsonSummary { diagnostics, unformatted } })
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{DEMO_RULE, finding, report_with};
    use super::*;
    use robusta_diagnostics::{DiagnosticService, Severity};

    #[test]
    fn omits_formatting_for_lint_and_reports_it_for_check() {
        let check = report_with(
            "src/C.java",
            Some(false),
            vec![finding(DEMO_RULE, Severity::Warning, "msg", 2, 5)],
        );
        let lint = report_with(
            "src/D.java",
            None,
            vec![finding(DEMO_RULE, Severity::Error, "boom", 1, 1)],
        );

        insta::assert_snapshot!(render(&[&check], true), @r#"
        {
          "files": [
            {
              "path": "src/C.java",
              "formatted": false,
              "diagnostics": [
                {
                  "ruleId": "demo",
                  "severity": "warning",
                  "message": "msg",
                  "line": 2,
                  "column": 5
                }
              ]
            }
          ],
          "summary": {
            "diagnostics": 1,
            "unformatted": 1
          }
        }
        "#);

        insta::assert_snapshot!(render(&[&lint], false), @r#"
        {
          "files": [
            {
              "path": "src/D.java",
              "diagnostics": [
                {
                  "ruleId": "demo",
                  "severity": "error",
                  "message": "boom",
                  "line": 1,
                  "column": 1
                }
              ]
            }
          ],
          "summary": {
            "diagnostics": 1
          }
        }
        "#);
    }

    #[test]
    fn clean_files_are_excluded_from_the_document() {
        let reporter = super::super::BufferedReporter::new(
            super::super::BufferedFormat::Json,
            true,
            super::super::ReportStream::Stdout,
            false,
        );
        let mut service = DiagnosticService::new(Box::new(reporter));
        service.report(report_with("src/Clean.java", Some(true), Vec::new()));
        let (_, document) = service.finish();

        insta::assert_snapshot!(document.expect("the json document"), @r#"
        {
          "files": [],
          "summary": {
            "diagnostics": 0,
            "unformatted": 0
          }
        }
        "#);
    }
}
