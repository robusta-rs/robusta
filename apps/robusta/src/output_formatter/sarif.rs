// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/apps/oxlint/src/output_formatter/sarif.rs

use std::borrow::Cow;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use rustc_hash::FxHashMap;
use serde::Serialize;

use robusta_diagnostics::{DiagnosticReporter, DiagnosticResult, FileReport, Info, Severity};
use robusta_linter::{Rule, UNUSED_SUPPRESSION_ID, WEBSITE_BASE_RULES_URL, rules};

use super::{FORMAT_RULE_ID, InternalFormatter, to_pretty_document};

const SARIF_VERSION: &str = "2.1.0";
/// The normative OASIS schema for SARIF 2.1.0. Mirrors of this document exist
/// and describe the same format, but validators that pin the canonical URI
/// treat them as different schemas.
const SARIF_SCHEMA: &str =
    "https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/schemas/sarif-schema-2.1.0.json";
const INFORMATION_URI: &str = "https://robusta.rs";
const UNUSED_SUPPRESSION_RULE_ID: &str = UNUSED_SUPPRESSION_ID.as_str();
const SYNTHETIC_ARTIFACT_RULE_ID: &str = "RBS0001";
const EXECUTION_NOTIFICATION_ID: &str = "RBS0999";

#[derive(Serialize)]
struct SarifLog {
    version: &'static str,
    #[serde(rename = "$schema")]
    schema: &'static str,
    runs: [SarifRun; 1],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRun {
    tool: SarifTool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    artifacts: Vec<SarifArtifact>,
    results: Vec<SarifResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    invocations: Option<[SarifInvocation; 1]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    column_kind: Option<&'static str>,
}

#[derive(Serialize)]
struct SarifTool {
    driver: SarifToolComponent,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifToolComponent {
    name: &'static str,
    version: &'static str,
    semantic_version: &'static str,
    information_uri: &'static str,
    rules: Vec<SarifReportingDescriptor>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notifications: Vec<SarifReportingDescriptor>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifReportingDescriptor {
    id: &'static str,
    name: &'static str,
    // GitHub code scanning requires these three texts, and at most 1024
    // characters in each description.
    short_description: SarifMessage,
    full_description: SarifMessage,
    help: SarifMessage,
    #[serde(skip_serializing_if = "Option::is_none")]
    help_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    properties: Option<SarifRuleProperties>,
}

#[derive(Serialize)]
struct SarifRuleProperties {
    category: &'static str,
    fix: &'static str,
}

#[derive(Serialize)]
struct SarifMessage {
    text: Cow<'static, str>,
}

#[derive(Serialize)]
struct SarifArtifact {
    location: SarifArtifactLocation,
}

#[derive(Serialize)]
struct SarifArtifactLocation {
    /// SARIF defines this as a URI reference, not a path. Reported paths
    /// already carry `/` on every platform, but the names between those
    /// separators are file data that URI syntax would otherwise read as
    /// structure, so [`artifact_uri`] encodes them.
    uri: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifResult {
    rule_id: Cow<'static, str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rule_index: Option<usize>,
    level: &'static str,
    message: SarifMessage,
    locations: [SarifLocation; 1],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifLocation {
    physical_location: SarifPhysicalLocation,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifPhysicalLocation {
    artifact_location: SarifArtifactLocation,
    /// Absent when the producer could not resolve a start line; SARIF then
    /// locates the result at the artifact rather than at coordinates that
    /// point nowhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<SarifRegion>,
}

/// A text region. `endColumn` is exclusive, so it addresses the character
/// following the last one in the region. Every optional component is omitted
/// rather than serialized as an out-of-range `0`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRegion {
    start_line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end_column: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifInvocation {
    execution_successful: bool,
    tool_execution_notifications: Vec<SarifNotification>,
}

#[derive(Serialize)]
struct SarifNotification {
    descriptor: SarifReportingDescriptorReference,
    level: &'static str,
    message: SarifMessage,
    locations: [SarifLocation; 1],
}

#[derive(Serialize)]
struct SarifReportingDescriptorReference {
    id: &'static str,
    index: usize,
}

#[derive(Default)]
struct ArtifactRegistry {
    artifacts: Vec<SarifArtifact>,
    indices: FxHashMap<String, usize>,
}

impl ArtifactRegistry {
    fn get_or_insert(&mut self, uri: &str) -> usize {
        if let Some(index) = self.indices.get(uri) {
            return *index;
        }

        let index = self.artifacts.len();
        self.indices.insert(uri.to_owned(), index);
        self.artifacts.push(SarifArtifact {
            location: SarifArtifactLocation { uri: uri.to_owned(), index: None },
        });
        index
    }
}

#[derive(Default)]
struct SarifBuilder {
    artifacts: ArtifactRegistry,
    rule_indices: FxHashMap<&'static str, usize>,
    rules: Vec<SarifReportingDescriptor>,
    results: Vec<SarifResult>,
    notifications: Vec<SarifNotification>,
    has_text_result_location: bool,
}

impl SarifBuilder {
    fn add_result(&mut self, info: Info) {
        let location = self.location_from_info(&info);
        self.has_text_result_location |= location.physical_location.region.is_some();
        let (rule_id, rule_index) = match info.rule_id {
            Some(rule_id) => {
                let rule_index = self.get_rule_index(&rule_id);
                (Cow::Owned(rule_id), rule_index)
            }
            None => (
                Cow::Borrowed(SYNTHETIC_ARTIFACT_RULE_ID),
                self.get_rule_index(SYNTHETIC_ARTIFACT_RULE_ID),
            ),
        };
        self.results.push(SarifResult {
            rule_id,
            rule_index,
            level: sarif_level(info.severity),
            message: sarif_message(info.message),
            locations: [location],
        });
    }

    /// Add a failure to read, write, or transform a file, which is a condition
    /// of the run rather than a result.
    fn add_notification(&mut self, info: Info) {
        let location = self.location_from_info(&info);
        self.notifications.push(SarifNotification {
            descriptor: SarifReportingDescriptorReference {
                id: EXECUTION_NOTIFICATION_ID,
                index: 0,
            },
            level: sarif_level(info.severity),
            message: sarif_message(info.message),
            locations: [location],
        });
    }

    fn location_from_info(&mut self, info: &Info) -> SarifLocation {
        let uri = artifact_uri(&info.filename).into_owned();
        let index = self.artifacts.get_or_insert(&uri);
        SarifLocation {
            physical_location: SarifPhysicalLocation {
                artifact_location: SarifArtifactLocation { uri, index: Some(index) },
                region: region(info),
            },
        }
    }

    /// The index of the rule's descriptor, or `None` for an ID without one.
    fn get_rule_index(&mut self, rule_id: &str) -> Option<usize> {
        if let Some(index) = self.rule_indices.get(rule_id) {
            return Some(*index);
        }

        let descriptor = match rule_id {
            FORMAT_RULE_ID => format_rule_descriptor(),
            SYNTHETIC_ARTIFACT_RULE_ID => synthetic_artifact_rule_descriptor(),
            UNUSED_SUPPRESSION_RULE_ID => unused_suppression_descriptor(),
            _ => rule_descriptor(rules::find_builtin_rule(rule_id)?),
        };
        let index = self.rules.len();
        self.rule_indices.insert(descriptor.id, index);
        self.rules.push(descriptor);
        Some(index)
    }

    fn finish(self) -> SarifLog {
        let has_notifications = !self.notifications.is_empty();
        let invocations = has_notifications.then_some([SarifInvocation {
            execution_successful: false,
            tool_execution_notifications: self.notifications,
        }]);
        let notifications =
            has_notifications.then(execution_notification_descriptor).into_iter().collect();

        SarifLog {
            version: SARIF_VERSION,
            schema: SARIF_SCHEMA,
            runs: [SarifRun {
                tool: SarifTool {
                    driver: SarifToolComponent {
                        name: "robusta",
                        version: env!("CARGO_PKG_VERSION"),
                        semantic_version: env!("CARGO_PKG_VERSION"),
                        information_uri: INFORMATION_URI,
                        rules: self.rules,
                        notifications,
                    },
                },
                artifacts: self.artifacts.artifacts,
                results: self.results,
                invocations,
                column_kind: self.has_text_result_location.then_some("unicodeCodePoints"),
            }],
        }
    }
}

#[derive(Debug)]
pub(super) struct SarifOutputFormatter;

impl InternalFormatter for SarifOutputFormatter {
    fn get_diagnostic_reporter(&self) -> Box<dyn DiagnosticReporter> {
        Box::new(SarifReporter::default())
    }
}

/// Holds the run's reports, since the document is written whole.
#[derive(Default)]
struct SarifReporter {
    reports: Vec<FileReport>,
}

impl DiagnosticReporter for SarifReporter {
    fn finish(&mut self, _: &DiagnosticResult) -> Option<String> {
        Some(render(&self.reports))
    }

    fn render_errors(&mut self, report: FileReport) -> Option<String> {
        self.reports.push(report);
        None
    }
}

fn render(reports: &[FileReport]) -> String {
    let mut builder = SarifBuilder::default();
    for report in reports {
        for info in report.infos() {
            if report.is_failure() {
                builder.add_notification(info);
            } else {
                builder.add_result(info);
            }
        }
    }
    to_pretty_document(&builder.finish())
}

fn rule_descriptor(rule: &dyn Rule) -> SarifReportingDescriptor {
    let meta = rule.meta();
    let id = meta.id.as_str();
    SarifReportingDescriptor {
        id,
        name: id,
        short_description: sarif_message(meta.summary),
        full_description: sarif_message(rule.documentation().trim_end()),
        help: sarif_message(meta.summary),
        help_uri: Some(format!("{WEBSITE_BASE_RULES_URL}/{id}")),
        properties: Some(SarifRuleProperties {
            category: meta.category.as_str(),
            fix: meta.fix.as_str(),
        }),
    }
}

fn format_rule_descriptor() -> SarifReportingDescriptor {
    SarifReportingDescriptor {
        id: FORMAT_RULE_ID,
        name: FORMAT_RULE_ID,
        short_description: sarif_message(
            "Reports files whose contents differ from the project's configured format.",
        ),
        full_description: sarif_message(
            "Reports files that `robusta format --fix` would change under the project's \
             formatter options.",
        ),
        help: sarif_message("Run `robusta format --fix` to format the file."),
        help_uri: None,
        properties: None,
    }
}

fn unused_suppression_descriptor() -> SarifReportingDescriptor {
    SarifReportingDescriptor {
        id: UNUSED_SUPPRESSION_RULE_ID,
        name: UNUSED_SUPPRESSION_RULE_ID,
        short_description: sarif_message("Reports suppressions that silence no finding."),
        full_description: sarif_message(
            "Reports `robusta:` names in `@SuppressWarnings` and `robusta-disable-line` or \
             `robusta-disable-next-line` comments that silence no finding.",
        ),
        help: sarif_message("Remove the unused suppression."),
        help_uri: None,
        properties: None,
    }
}

fn synthetic_artifact_rule_descriptor() -> SarifReportingDescriptor {
    SarifReportingDescriptor {
        id: SYNTHETIC_ARTIFACT_RULE_ID,
        name: "robusta-diagnostic",
        short_description: sarif_message("Robusta diagnostic"),
        full_description: sarif_message(
            "A Robusta diagnostic that is associated with an artifact but not with a lint rule.",
        ),
        help: sarif_message("Fix the problem the message describes, such as a syntax error."),
        help_uri: None,
        properties: None,
    }
}

fn execution_notification_descriptor() -> SarifReportingDescriptor {
    SarifReportingDescriptor {
        id: EXECUTION_NOTIFICATION_ID,
        name: "robusta-execution",
        short_description: sarif_message("Robusta execution diagnostic"),
        full_description: sarif_message(
            "A Robusta diagnostic about a file that could not be read, written, or transformed.",
        ),
        help: sarif_message("Fix the problem the message describes and run Robusta again."),
        help_uri: None,
        properties: None,
    }
}

fn sarif_level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Advice => "note",
    }
}

fn sarif_message(text: impl Into<Cow<'static, str>>) -> SarifMessage {
    SarifMessage { text: text.into() }
}

/// Everything a URI path may carry as itself: RFC 3986's unreserved set, plus
/// `/`, which stays a separator rather than becoming name data. Every other
/// byte — a space, `#`, `?`, `%`, a control character, or one byte of a
/// non-ASCII UTF-8 name — is percent-encoded, so the reference decodes back to
/// the reported path exactly.
const PATH_DATA: AsciiSet =
    NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~').remove(b'/');

/// A reported display path as a SARIF `artifactLocation.uri`.
///
/// This is a lexical conversion: it reads no filesystem, resolves nothing, and
/// requires no artifact to exist, so a path named only by a diagnostic stays
/// reportable. Encoding `:` is what keeps a path a path — an unencoded first
/// segment such as `C:` or `notes:2026` would parse as a URI scheme — while a
/// leading `/` still marks an absolute path and a leading `//` still gives a
/// UNC server the reference's authority position. An encoded drive letter is
/// the first path segment rather than an authority, so a drive path stays a
/// relative reference instead of becoming a `file:` URI; re-rooting it would
/// name an artifact the run never selected.
fn artifact_uri(path: &str) -> Cow<'_, str> {
    utf8_percent_encode(path, &PATH_DATA).into()
}

/// A region needs a start line to address anything; without one the result
/// carries its artifact location alone.
fn region(info: &Info) -> Option<SarifRegion> {
    let Info { start, end, .. } = info;
    (start.line != 0).then(|| SarifRegion {
        start_line: start.line,
        start_column: nonzero(start.column),
        end_line: nonzero(end.line),
        end_column: nonzero(end.column),
    })
}

fn nonzero(value: usize) -> Option<usize> {
    (value != 0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::super::format_diagnostic;
    use super::super::test_support::{
        DEMO_RULE, RULELESS, UNDESCRIBED_RULE, finding, position, ranged_finding, report_with,
        unpositioned_finding,
    };
    use super::*;
    use cow_utils::CowUtils;

    /// A built-in rule, whose summary describes it.
    const DESCRIBED_RULE: &str = "uppercase-long-suffix";

    fn render_run(reports: &[FileReport]) -> serde_json::Value {
        let mut document: serde_json::Value = serde_json::from_str(&render(reports)).unwrap();
        document["runs"][0].take()
    }

    #[test]
    fn collects_rules_with_descriptions_and_results() {
        let report = report_with(
            "src/C.java",
            vec![
                format_diagnostic(),
                ranged_finding(
                    DESCRIBED_RULE,
                    Severity::Warning,
                    "msg",
                    position(2, 5),
                    position(3, 12),
                ),
                ranged_finding(
                    UNDESCRIBED_RULE,
                    Severity::Error,
                    "bare",
                    position(4, 9),
                    position(4, 14),
                ),
            ],
        );
        let rendered = render(&[report]);
        let normalized = rendered.cow_replace(env!("CARGO_PKG_VERSION"), "<version>");
        insta::assert_snapshot!(normalized, @r#"
        {
          "version": "2.1.0",
          "$schema": "https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/schemas/sarif-schema-2.1.0.json",
          "runs": [
            {
              "tool": {
                "driver": {
                  "name": "robusta",
                  "version": "<version>",
                  "semanticVersion": "<version>",
                  "informationUri": "https://robusta.rs",
                  "rules": [
                    {
                      "id": "format",
                      "name": "format",
                      "shortDescription": {
                        "text": "Reports files whose contents differ from the project's configured format."
                      },
                      "fullDescription": {
                        "text": "Reports files that `robusta format --fix` would change under the project's formatter options."
                      },
                      "help": {
                        "text": "Run `robusta format --fix` to format the file."
                      }
                    },
                    {
                      "id": "uppercase-long-suffix",
                      "name": "uppercase-long-suffix",
                      "shortDescription": {
                        "text": "Reports integer literals with the visually ambiguous lowercase `l` long suffix."
                      },
                      "fullDescription": {
                        "text": "Replaces the visually ambiguous lowercase `l` suffix on integer literals."
                      },
                      "help": {
                        "text": "Reports integer literals with the visually ambiguous lowercase `l` long suffix."
                      },
                      "helpUri": "https://robusta.rs/docs/guide/usage/linter/rules/uppercase-long-suffix",
                      "properties": {
                        "category": "style",
                        "fix": "fixable_fix"
                      }
                    }
                  ]
                }
              },
              "artifacts": [
                {
                  "location": {
                    "uri": "src/C.java"
                  }
                }
              ],
              "results": [
                {
                  "ruleId": "format",
                  "ruleIndex": 0,
                  "level": "error",
                  "message": {
                    "text": "file is not formatted; run `robusta format --fix`"
                  },
                  "locations": [
                    {
                      "physicalLocation": {
                        "artifactLocation": {
                          "uri": "src/C.java",
                          "index": 0
                        },
                        "region": {
                          "startLine": 1,
                          "startColumn": 1,
                          "endLine": 1,
                          "endColumn": 1
                        }
                      }
                    }
                  ]
                },
                {
                  "ruleId": "uppercase-long-suffix",
                  "ruleIndex": 1,
                  "level": "warning",
                  "message": {
                    "text": "msg"
                  },
                  "locations": [
                    {
                      "physicalLocation": {
                        "artifactLocation": {
                          "uri": "src/C.java",
                          "index": 0
                        },
                        "region": {
                          "startLine": 2,
                          "startColumn": 5,
                          "endLine": 3,
                          "endColumn": 12
                        }
                      }
                    }
                  ]
                },
                {
                  "ruleId": "undescribed",
                  "level": "error",
                  "message": {
                    "text": "bare"
                  },
                  "locations": [
                    {
                      "physicalLocation": {
                        "artifactLocation": {
                          "uri": "src/C.java",
                          "index": 0
                        },
                        "region": {
                          "startLine": 4,
                          "startColumn": 9,
                          "endLine": 4,
                          "endColumn": 14
                        }
                      }
                    }
                  ]
                }
              ],
              "columnKind": "unicodeCodePoints"
            }
          ]
        }
        "#);
    }

    /// Every path shape the CLI can report, with the URI reference it must
    /// produce. The separators and the unreserved characters stay literal; a
    /// name's own bytes do not.
    const URI_CASES: &[(&str, &str)] = &[
        // An ordinary path is already a URI reference and stays byte-identical.
        ("src/main/java/C.java", "src/main/java/C.java"),
        ("src/a-b_c.d~e.java", "src/a-b_c.d~e.java"),
        // A space and a fragment marker are name data, not URI syntax.
        ("src/Example #1.java", "src/Example%20%231.java"),
        // A name that only looks pre-encoded is encoded once more, so it stays
        // distinct from the name that really holds a space.
        ("src/Example%20.java", "src/Example%2520.java"),
        ("src/Which?.java", "src/Which%3F.java"),
        ("src/a\u{1}b.java", "src/a%01b.java"),
        ("src/Caf\u{e9}.java", "src/Caf%C3%A9.java"),
        // Outside Windows a backslash is part of a file name.
        (r"src\A.java", "src%5CA.java"),
        // A colon in the first segment would otherwise read as a scheme, so a
        // relative path stays relative and a drive letter stays a directory.
        ("notes:2026/C.java", "notes%3A2026/C.java"),
        ("C:/temp/Example #1.java", "C%3A/temp/Example%20%231.java"),
        // A leading slash still means absolute, and a leading double slash
        // still puts the UNC server in the reference's authority position.
        ("/tmp/a b/C.java", "/tmp/a%20b/C.java"),
        ("//server/share/a b/C.java", "//server/share/a%20b/C.java"),
    ];

    #[test]
    fn artifact_uris_encode_name_data_and_keep_separators() {
        for (path, expected) in URI_CASES {
            assert_eq!(artifact_uri(path), *expected, "{path}");
        }
    }

    /// The conversion is lossless: percent-decoding a reference recovers the
    /// path the run selected, which is what makes the SARIF artifact the same
    /// file the rest of the output names.
    #[test]
    fn artifact_uris_decode_back_to_the_reported_path() {
        for (path, _) in URI_CASES {
            let uri = artifact_uri(path);
            let decoded = percent_encoding::percent_decode_str(&uri)
                .decode_utf8()
                .expect("an encoded UTF-8 path decodes as UTF-8");
            assert_eq!(decoded, *path);
        }
    }

    /// Guards the encoding set itself rather than the individual cases: a URI
    /// path may hold unreserved characters, the `/` separator, and nothing
    /// else that is not a complete percent-escape.
    #[test]
    fn artifact_uris_hold_only_unreserved_characters_separators_and_escapes() {
        for (path, _) in URI_CASES {
            let uri = artifact_uri(path);
            let mut bytes = uri.bytes();
            while let Some(byte) = bytes.next() {
                if byte == b'%' {
                    let escape: Vec<u8> = bytes.by_ref().take(2).collect();
                    assert!(
                        escape.len() == 2 && escape.iter().all(u8::is_ascii_hexdigit),
                        "{uri}: truncated escape"
                    );
                } else {
                    assert!(
                        byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte),
                        "{uri}: unencoded {byte:#04x}"
                    );
                }
            }
        }
    }

    #[test]
    fn omits_the_region_when_no_start_line_resolved() {
        let report = report_with(
            "src/C.java",
            vec![unpositioned_finding(DEMO_RULE, Severity::Error, "no location")],
        );
        let rendered = render(&[report]);

        assert!(rendered.contains(r#""uri": "src/C.java""#), "{rendered}");
        assert!(!rendered.contains("region"), "{rendered}");
        assert!(!rendered.contains("columnKind"), "{rendered}");
    }

    #[test]
    fn registers_rules_and_artifacts_once_in_first_occurrence_order() {
        let first = report_with(
            "src/A.java",
            vec![
                format_diagnostic(),
                finding(UNDESCRIBED_RULE, Severity::Error, "one", 1, 1),
                finding(DESCRIBED_RULE, Severity::Warning, "two", 2, 1),
            ],
        );
        let second = report_with(
            "src/B.java",
            vec![
                format_diagnostic(),
                finding("modifier-order", Severity::Warning, "three", 1, 1),
                finding(DESCRIBED_RULE, Severity::Warning, "four", 2, 1),
            ],
        );
        let run = render_run(&[first, second]);

        let ids = run["tool"]["driver"]["rules"].as_array().unwrap().iter().map(|rule| &rule["id"]);
        assert!(ids.eq([FORMAT_RULE_ID, DESCRIBED_RULE, "modifier-order"]), "{run}");
        assert_eq!(
            run["artifacts"],
            serde_json::json!([
                { "location": { "uri": "src/A.java" } },
                { "location": { "uri": "src/B.java" } },
            ])
        );
        let indices: Vec<_> = run["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|result| {
                let location = &result["locations"][0]["physicalLocation"];
                (result["ruleIndex"].as_u64(), location["artifactLocation"]["index"].as_u64())
            })
            .collect();
        assert_eq!(
            indices,
            [
                (Some(0), Some(0)),
                (None, Some(0)),
                (Some(1), Some(0)),
                (Some(0), Some(1)),
                (Some(2), Some(1)),
                (Some(1), Some(1)),
            ]
        );
    }

    #[test]
    fn every_code_has_the_texts_github_requires() {
        let codes = rules::builtin_rules().iter().map(|rule| rule.id().as_str()).chain([
            FORMAT_RULE_ID,
            UNUSED_SUPPRESSION_RULE_ID,
            RULELESS,
        ]);
        let findings = codes.map(|code| finding(code, Severity::Error, "msg", 1, 1)).collect();
        let run = render_run(&[report_with("src/C.java", findings)]);

        let results = run["results"].as_array().unwrap();
        for (index, result) in results.iter().enumerate() {
            assert_eq!(result["ruleIndex"], index, "{result}");
            let rule = &run["tool"]["driver"]["rules"][index];
            assert_eq!(rule["id"], result["ruleId"]);
            assert!(rule["help"]["text"].as_str().is_some_and(|text| !text.is_empty()), "{rule}");
            for description in ["shortDescription", "fullDescription"] {
                let text = rule[description]["text"].as_str().unwrap_or_default();
                let length = text.chars().count();
                assert!((1..=1024).contains(&length), "{length} characters: {rule}");
            }
        }
    }

    #[test]
    fn a_diagnostic_without_a_rule_uses_the_synthetic_rule() {
        let report = report_with(
            "src/Broken.java",
            vec![finding(RULELESS, Severity::Error, "expected a member name", 4, 9)],
        );
        let run = render_run(&[report]);
        let result = &run["results"][0];

        assert_eq!(result["ruleId"], SYNTHETIC_ARTIFACT_RULE_ID);
        assert_eq!(result["ruleIndex"], 0);
        assert_eq!(result["level"], "error");
        assert_eq!(run["tool"]["driver"]["rules"][0]["id"], SYNTHETIC_ARTIFACT_RULE_ID);
        assert!(run.get("invocations").is_none(), "{run}");
    }

    #[test]
    fn a_file_the_tool_could_not_process_is_an_execution_notification() {
        let report = report_with(
            "src/Locked.java",
            vec![unpositioned_finding(RULELESS, Severity::Error, "src/Locked.java: denied")],
        )
        .with_failure();
        let run = render_run(&[report]);

        assert_eq!(run["results"], serde_json::json!([]));
        assert_eq!(run["tool"]["driver"]["notifications"][0]["id"], EXECUTION_NOTIFICATION_ID);
        assert!(run.get("columnKind").is_none(), "{run}");
        insta::assert_snapshot!(serde_json::to_string_pretty(&run["invocations"]).unwrap(), @r#"
        [
          {
            "executionSuccessful": false,
            "toolExecutionNotifications": [
              {
                "descriptor": {
                  "id": "RBS0999",
                  "index": 0
                },
                "level": "error",
                "message": {
                  "text": "src/Locked.java: denied"
                },
                "locations": [
                  {
                    "physicalLocation": {
                      "artifactLocation": {
                        "uri": "src/Locked.java",
                        "index": 0
                      }
                    }
                  }
                ]
              }
            ]
          }
        ]
        "#);
    }

    #[test]
    fn advice_maps_to_note() {
        let report = report_with(
            "src/C.java",
            vec![finding(DEMO_RULE, Severity::Advice, "consider this", 2, 5)],
        );

        assert_eq!(render_run(&[report])["results"][0]["level"], "note");
    }

    #[test]
    fn empty_input_registers_no_rules() {
        let run = render_run(&[]);

        assert_eq!(run["tool"]["driver"]["rules"], serde_json::json!([]));
        assert_eq!(run["results"], serde_json::json!([]));
        for absent in ["artifacts", "invocations", "columnKind"] {
            assert!(run.get(absent).is_none(), "{absent}: {run}");
        }
    }
}
