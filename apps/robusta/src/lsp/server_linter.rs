use std::sync::Arc;

use robusta_allocator::AllocatorPool;
use robusta_language_server::{
    Capabilities, CodeActionParams, ConcurrentHashMap, DiagnosticMode, DiagnosticResult, LineIndex,
    TextDocument, Tool,
};
use robusta_linter::{LintDiagnostic, LintOptions};
use tower_lsp_server::gen_lsp_types::{
    CodeActionKind, CodeActionOptions, CodeActionProvider, CodeActionResponse, Diagnostic,
    DiagnosticOptions, DiagnosticProvider, Range, ServerCapabilities, Uri,
};

use crate::{
    baseline::Baseline,
    core::config::SelectionFeatures,
    lsp::{
        code_actions::apply_fix_code_actions,
        error_with_position::{
            LinterCodeAction, generate_inverted_diagnostics, hidden_message_to_lsp_diagnostic,
            message_to_code_action, message_to_lsp_diagnostic,
        },
        server_tool::{ServerScope, read_text},
    },
    service::{FileFailure, LintPass, check_syntax, lint_text},
};

type CodeActions = Arc<[LinterCodeAction]>;

pub struct ServerLinter {
    scope: Arc<ServerScope>,
    /// The root directory's baseline, or the error that keeps it from being read.
    baseline: Result<Option<Baseline>, String>,
    allocator_pool: AllocatorPool,
    /// The code actions of each open file, with the text whose lint they come from.
    code_actions: ConcurrentHashMap<Uri, (Arc<str>, CodeActions)>,
}

impl Tool for ServerLinter {
    fn get_code_actions_or_commands(
        &self,
        params: CodeActionParams,
    ) -> Result<Vec<CodeActionResponse>, String> {
        if params
            .context
            .only
            .as_ref()
            .is_some_and(|only| !only.contains(&CodeActionKind::QuickFix))
        {
            return Ok(Vec::new());
        }
        let actions = self.get_code_actions(&params.document)?;
        Ok(actions
            .iter()
            .filter(|action| range_overlaps(params.range, action.range))
            .flat_map(|action| apply_fix_code_actions(action, &params))
            .map(CodeActionResponse::CodeAction)
            .collect())
    }

    /// Lint a file with the current linter
    /// - If the file is not lintable or ignored, an empty vector is returned
    fn run_diagnostic(&self, document: TextDocument) -> DiagnosticResult {
        self.run_file(&document).map(|(diagnostics, _)| Some(diagnostics))
    }

    fn run_diagnostic_on_change(&self, document: TextDocument) -> DiagnosticResult {
        self.run_diagnostic(document)
    }

    fn remove_uri_cache(&self, uri: &Uri) {
        self.code_actions.pin().remove(uri);
    }
}

/// Returns `true` if LSP ranges `a` and `b` overlap or touch, as a cursor at a finding's end does.
fn range_overlaps(a: Range, b: Range) -> bool {
    a.start <= b.end && a.end >= b.start
}

impl ServerLinter {
    pub fn new(scope: Arc<ServerScope>, baseline: Result<Option<Baseline>, String>) -> Self {
        Self {
            scope,
            baseline,
            allocator_pool: AllocatorPool::new(1),
            code_actions: ConcurrentHashMap::default(),
        }
    }

    pub fn server_capabilities(
        capabilities: &mut ServerCapabilities,
        backend_capabilities: &mut Capabilities,
    ) {
        capabilities.code_action_provider =
            Some(CodeActionProvider::CodeActionOptions(CodeActionOptions {
                code_action_kinds: Some(vec![CodeActionKind::QuickFix]),
                ..Default::default()
            }));

        // The server supports pull and push diagnostics.
        // Only use push diagnostics if the client does not support pull diagnostics,
        // or we cannot ask the client to refresh diagnostics.
        if !backend_capabilities.pull_diagnostics || !backend_capabilities.refresh_diagnostics {
            backend_capabilities.diagnostic_mode = DiagnosticMode::Push;
        } else {
            backend_capabilities.diagnostic_mode = DiagnosticMode::Pull;
        }

        // tell the client we support pull diagnostics
        capabilities.diagnostic_provider =
            if backend_capabilities.diagnostic_mode == DiagnosticMode::Pull {
                Some(DiagnosticProvider::DiagnosticOptions(DiagnosticOptions::default()))
            } else {
                None
            };
    }

    /// The code actions for the text of `document`, which is linted unless its last lint was of
    /// the same text.
    fn get_code_actions(&self, document: &TextDocument) -> Result<CodeActions, String> {
        let last_lint = self.code_actions.pin().get(document.uri).cloned();
        match (last_lint, &document.text) {
            (Some((linted, actions)), Some(text)) if Arc::ptr_eq(&linted, text) => Ok(actions),
            _ => self.run_file(document).map(|(_, actions)| actions),
        }
    }

    /// Lint a single file, and keep its code actions while it is open.
    fn run_file(&self, document: &TextDocument) -> Result<(Vec<Diagnostic>, CodeActions), String> {
        let (diagnostics, code_actions) = self.lint(document)?;
        let code_actions = CodeActions::from(code_actions);
        if let Some(text) = &document.text {
            let last_lint = (Arc::clone(text), Arc::clone(&code_actions));
            self.code_actions.pin().insert(document.uri.clone(), last_lint);
        }
        Ok((diagnostics, code_actions))
    }

    /// Returns no diagnostics if the file is ignored.
    fn lint(
        &self,
        document: &TextDocument,
    ) -> Result<(Vec<Diagnostic>, Vec<LinterCodeAction>), String> {
        let uri = document.uri;
        let Some(file) = self.scope.select(uri, SelectionFeatures::LINT)? else {
            return Ok(Default::default());
        };

        let source_text = read_text(document, &file.path)?;
        let pass = LintPass {
            linter: file.linter().expect("selection drops a file that is not linted"),
            options: LintOptions {
                report_unused_suppressions: self.scope.run_options().report_unused_suppressions,
                with_ignore_fixes: true,
                timings: None,
            },
            allocator_pool: &self.allocator_pool,
        };
        let result = match &self.baseline {
            Ok(baseline) => lint_text(&source_text, pass).map(|mut found| {
                let applied =
                    baseline.as_ref().and_then(|baseline| baseline.apply(&file.path, &mut found));
                let (obsolete, hidden) =
                    applied.map_or_default(|(record, hidden)| (record.diagnostics(), hidden));
                (obsolete, found, hidden)
            }),
            // `robusta lint` reports no findings without its baseline.
            Err(_) => check_syntax(&source_text, &self.allocator_pool).map(|()| Default::default()),
        };
        let (errors, found, hidden) = match result {
            Ok(diagnostics) => diagnostics,
            Err(FileFailure::Rejected { errors, .. }) => (errors, Vec::new(), Vec::new()),
            Err(FileFailure::Tool { message }) => return Err(message),
        };
        // `LineIndex` is only created if it's needed
        if errors.is_empty() && found.is_empty() && hidden.is_empty() {
            return Ok(Default::default());
        }

        let line_index = LineIndex::new(&source_text);
        let mut diagnostics = errors
            .iter()
            .chain(found.iter().map(LintDiagnostic::diagnostic))
            .map(|message| message_to_lsp_diagnostic(message, uri, &line_index))
            .chain(hidden.iter().map(|message| {
                hidden_message_to_lsp_diagnostic(message.diagnostic(), uri, &line_index)
            }))
            .collect::<Vec<_>>();
        diagnostics.append(&mut generate_inverted_diagnostics(&diagnostics, uri));
        let code_actions = found
            .iter()
            .chain(&hidden)
            .filter_map(|message| message_to_code_action(message, &line_index))
            .collect();
        Ok((diagnostics, code_actions))
    }
}

#[cfg(test)]
mod tests_builder {
    use robusta_language_server::{Capabilities, DiagnosticMode};
    use tower_lsp_server::gen_lsp_types::ServerCapabilities;

    use crate::lsp::server_linter::ServerLinter;

    #[test]
    fn test_server_capabilities_diagnostic_mode() {
        for (pull_diagnostics, refresh_diagnostics, expected) in [
            (true, true, DiagnosticMode::Pull),
            (false, true, DiagnosticMode::Push),
            (true, false, DiagnosticMode::Push),
            (false, false, DiagnosticMode::Push),
        ] {
            let mut capabilities =
                Capabilities { pull_diagnostics, refresh_diagnostics, ..Default::default() };
            let mut server_capabilities = ServerCapabilities::default();
            ServerLinter::server_capabilities(&mut server_capabilities, &mut capabilities);

            let offers_pull = server_capabilities.diagnostic_provider.is_some();
            assert_eq!(offers_pull, expected == DiagnosticMode::Pull);
            assert_eq!(capabilities.diagnostic_mode, expected);
        }
    }
}

#[cfg(test)]
mod test {
    use robusta_language_server::{CodeActionParams, TextDocument, Tool};
    use tower_lsp_server::gen_lsp_types::{
        CodeActionContext, CodeActionKind, MessageType, Position, Range,
    };

    use crate::lsp::{server_tool::ServerToolBuilder, tester::Tester};

    #[test]
    fn test_no_errors() {
        Tester::new("fixtures/lsp/no_errors").test_and_snapshot_single_file("HelloWorld.java");
    }

    #[test]
    fn test_unused_import() {
        Tester::new("fixtures/lsp/unused_import")
            .test_and_snapshot_single_file("UnusedImport.java");
    }

    #[test]
    fn test_unsafe_fix() {
        Tester::new("fixtures/lsp/unsafe_fix").test_and_snapshot_single_file("UnsafeFix.java");
    }

    #[test]
    fn test_silence_finding() {
        Tester::new("fixtures/lsp/silence_finding")
            .test_and_snapshot_multiple_file(&["DisabledRule.java", "TextBlock.java"]);
    }

    #[test]
    fn test_code_actions_of_the_requested_range_and_kind() {
        let tester = Tester::new("fixtures/lsp/unused_import");
        let tool = tester.create_tool();
        let uri = tester.get_file_uri("UnusedImport.java");
        let count = |start, end, only| {
            let params = CodeActionParams {
                document: TextDocument::new(&uri, None),
                range: Range::new(start, end),
                context: CodeActionContext { only, ..Default::default() },
                versioned_edits: false,
            };
            tool.get_code_actions_or_commands(params).unwrap().len()
        };

        // The finding is `List`, at 17 to 21 in the first line.
        let [start, inside, end] = [17, 19, 21].map(|character| Position::new(0, character));
        for position in [start, inside, end] {
            assert_eq!(count(position, position, None), 2, "{position:?}");
        }
        assert_eq!(count(Position::new(0, 0), Position::new(0, 16), None), 0);
        assert_eq!(count(Position::new(1, 0), Position::new(9, 0), None), 0);

        assert_eq!(count(start, end, Some(vec![CodeActionKind::QuickFix])), 2);
        assert_eq!(count(start, end, Some(vec![CodeActionKind::SourceFixAll])), 0);
    }

    #[test]
    fn test_code_actions_follow_the_text_in_the_editor() {
        let tester = Tester::new("fixtures/lsp/unused_import");
        let tool = tester.create_tool();
        let uri = tester.get_file_uri("UnusedImport.java");
        let range = Range::new(Position::new(0, 0), Position::new(9, 0));
        let titles = |text: &str| {
            let document = TextDocument::new(&uri, Some(text.into()));
            let actions = Tester::get_code_actions(&tool, document, range);
            actions.into_iter().map(|action| action.title).collect::<Vec<_>>()
        };

        let linted = "import java.util.List;\n\nclass Example {}\n";
        tool.run_diagnostic(TextDocument::new(&uri, Some(linted.into()))).unwrap();
        assert_eq!(titles("class Example {}\n"), [""; 0]);
        assert_eq!(
            titles("class Example { ; }\n"),
            ["Fix redundant-semicolons problem", "Disable redundant-semicolons for this line"]
        );
    }

    #[test]
    fn test_utf16_positions() {
        Tester::new("fixtures/lsp/non_bmp").test_and_snapshot_single_file("NonBmp.java");
    }

    #[test]
    fn test_invalid_syntax_file() {
        Tester::new("fixtures/lsp/invalid_syntax").test_and_snapshot_single_file("Unclosed.java");
    }

    #[test]
    fn test_root_ignore_patterns() {
        Tester::new("fixtures/lsp/ignore_patterns")
            .test_and_snapshot_multiple_file(&["Ignored.java", "nested/NotIgnored.java"]);
    }

    #[test]
    fn test_lint_ignore_patterns() {
        Tester::new("fixtures/lsp/tool_ignore_patterns")
            .test_and_snapshot_multiple_file(&["NotFormatted.java", "NotLinted.java"]);
    }

    /// The ignored file is not in the repository, so linting it would fail to read it.
    #[test]
    fn test_gitignore() {
        Tester::new("fixtures/lsp/gitignore")
            .test_and_snapshot_multiple_file(&["build/Ignored.java", "src/NotIgnored.java"]);
    }

    #[test]
    fn test_not_a_java_file() {
        let tester = Tester::new("fixtures/lsp/unused_import");
        let tool = tester.create_tool();
        let content = Some("import java.util.List;\n\nclass Example {}\n".into());

        let uri = tester.get_file_uri("Example.java");
        let diagnostics = tool.run_diagnostic(TextDocument::new(&uri, content.clone()));
        assert_eq!(diagnostics.unwrap().unwrap().len(), 1);

        let uri = tester.get_file_uri("Example.txt");
        assert_eq!(tool.run_diagnostic(TextDocument::new(&uri, content)), Ok(Some(vec![])));
    }

    #[test]
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    fn test_root_in_another_case() {
        let tool = Tester::new("fixtures/lsp/ignore_patterns").create_tool();
        let tester = Tester::new("fixtures/LSP/Ignore_Patterns");
        for (file, expected) in [("Ignored.java", 0), ("nested/NotIgnored.java", 1)] {
            let uri = tester.get_file_uri(file);
            let diagnostics = tool.run_diagnostic(TextDocument::new(&uri, None));
            assert_eq!(diagnostics.unwrap().unwrap().len(), expected, "{file}");
        }
    }

    #[test]
    fn test_workspace_folder_configs() {
        for root in
            ["fixtures/lsp/workspace_folders/first", "fixtures/lsp/workspace_folders/second"]
        {
            Tester::new(root).test_and_snapshot_single_file("Example.java");
        }
    }

    #[test]
    fn test_report_unused_suppressions() {
        Tester::new("fixtures/lsp/unused_suppressions")
            .test_and_snapshot_single_file("UnusedSuppression.java");
    }

    #[test]
    fn test_invalid_config() {
        let tester = Tester::new("fixtures/lsp/invalid_config");
        let (tool, client_messages) = ServerToolBuilder::build(&tester.get_root_uri());

        assert_eq!(client_messages.len(), 1);
        assert_eq!(client_messages[0].r#type, MessageType::Error);
        assert!(client_messages[0].message.contains("unknown field `unknown`"));

        let uri = tester.get_file_uri("Example.java");
        assert_eq!(tool.run_diagnostic(TextDocument::new(&uri, None)), Ok(Some(vec![])));
    }

    #[test]
    fn test_baseline() {
        Tester::new("fixtures/lsp/baseline").test_and_snapshot_multiple_file(&[
            "Allowed.java",
            "Exceeded.java",
            "Obsolete.java",
            "Warning.java",
        ]);
    }

    #[test]
    fn test_invalid_baseline() {
        let tester = Tester::new("fixtures/lsp/invalid_baseline");
        let (tool, client_messages) = ServerToolBuilder::build(&tester.get_root_uri());

        assert_eq!(client_messages.len(), 1);
        assert_eq!(client_messages[0].r#type, MessageType::Error);
        assert!(client_messages[0].message.starts_with("robusta-suppressions.json: "));

        let uri = tester.get_file_uri("Example.java");
        for (text, expected) in [
            ("import java.util.List;\n\nclass Example {}\n", 0),
            ("class Example { int field; int field; }\n", 0),
            ("class Example { int; }\n", 1),
        ] {
            let diagnostics = tool.run_diagnostic(TextDocument::new(&uri, Some(text.into())));
            assert_eq!(diagnostics.unwrap().unwrap().len(), expected, "{text}");
        }
    }

    #[test]
    fn test_invalid_nested_config_reported_once() {
        let tester = Tester::new("fixtures/lsp/invalid_nested_config");
        let tool = tester.create_tool();
        let uri = tester.get_file_uri("nested/Example.java");

        let error = tool.run_diagnostic(TextDocument::new(&uri, None)).unwrap_err();
        assert!(error.contains("unknown field `unknown`"));
        assert_eq!(tool.run_diagnostic(TextDocument::new(&uri, None)), Ok(Some(vec![])));
    }

    #[test]
    fn test_invalid_nested_config_reported_for_code_actions() {
        let tester = Tester::new("fixtures/lsp/invalid_nested_config");
        let uri = tester.get_file_uri("nested/Example.java");
        let params = CodeActionParams {
            document: TextDocument::new(&uri, None),
            range: Range::default(),
            context: CodeActionContext::default(),
            versioned_edits: false,
        };

        let error = tester.create_tool().get_code_actions_or_commands(params).unwrap_err();
        assert!(error.contains("unknown field `unknown`"));
    }
}
