use std::sync::Arc;

use robusta_allocator::AllocatorPool;
use robusta_language_server::{
    Capabilities, CodeActionParams, ConcurrentHashMap, DiagnosticMode, DiagnosticResult,
    ExecuteCommandParams, LineIndex, TextDocument, Tool,
};
use robusta_linter::{FixKind, LintOptions, Linter, RuleSeverityConfig, RunOptions};
use tower_lsp_server::{
    gen_lsp_types::{
        CodeAction, CodeActionKind, CodeActionOptions, CodeActionProvider, CodeActionResponse,
        Diagnostic, DiagnosticOptions, DiagnosticProvider, ExecuteCommandOptions, Range,
        ServerCapabilities, TextEdit, Uri, WorkDoneProgressOptions, WorkspaceEdit,
    },
    jsonrpc::{Error, ErrorCode},
};

use crate::{
    baseline::Baseline,
    core::config::SelectionFeatures,
    lsp::{
        code_actions::{
            CODE_ACTION_KIND_SOURCE_FIX_ALL_ROBUSTA,
            CODE_ACTION_KIND_SOURCE_FIX_ALL_UNSAFE_ROBUSTA, apply_all_fix_code_action,
            apply_fix_code_actions, includes_fix_all,
        },
        commands::FIX_ALL_COMMAND_ID,
        error_with_position::{
            LinterCodeAction, finding_to_lsp_diagnostic, generate_inverted_diagnostics,
            hidden_message_to_lsp_diagnostic, message_to_code_action, message_to_lsp_diagnostic,
        },
        options::{Run, ServerOptions},
        server_formatter::minimal_text_edit,
        server_tool::{ServerScope, read_text},
    },
    service::{FileFailure, LintPass, check_syntax, lint_text, transform_lint_source},
};

type CodeActions = Arc<[LinterCodeAction]>;

pub struct ServerLinter {
    scope: Arc<ServerScope>,
    /// The root directory's baseline, or the error that keeps it from being read.
    baseline: Result<Option<Baseline>, String>,
    options: Arc<ServerOptions>,
    allocator_pool: AllocatorPool,
    /// The code actions of each open file, with the text whose lint they come from.
    code_actions: ConcurrentHashMap<Uri, (Arc<str>, CodeActions)>,
}

impl Tool for ServerLinter {
    fn execute_command(
        &self,
        params: ExecuteCommandParams,
    ) -> Result<Option<WorkspaceEdit>, Error> {
        if params.command != FIX_ALL_COMMAND_ID {
            return Err(Error::new(ErrorCode::InvalidParams));
        }

        let edit = self.fix_all(&params.document, FixKind::SAFE_FIX).map_err(|message| Error {
            code: ErrorCode::ServerError(1),
            message: message.into(),
            data: None,
        })?;
        Ok(edit.map(|edit| params.document.workspace_edit(vec![edit], params.versioned_edits)))
    }

    fn get_code_actions_or_commands(
        &self,
        params: CodeActionParams,
    ) -> Result<Vec<CodeActionResponse>, String> {
        // if `only` is not provided, only return quickfixes
        let only = params.context.only.as_deref().unwrap_or(&[CodeActionKind::QuickFix]);
        let mut code_actions = vec![];
        let mut offers_fix_all = false;
        for kind in only {
            if *kind == CodeActionKind::QuickFix {
                let actions = self.get_code_actions(&params.document)?;
                code_actions.extend(
                    actions
                        .iter()
                        .filter(|action| range_overlaps(params.range, action.range))
                        .flat_map(|action| apply_fix_code_actions(action, &params)),
                );
            } else if *kind == CODE_ACTION_KIND_SOURCE_FIX_ALL_UNSAFE_ROBUSTA {
                code_actions.extend(self.fix_all_code_action(&params, FixKind::ALL)?);
            } else if includes_fix_all(kind) && !offers_fix_all {
                offers_fix_all = true;
                code_actions.extend(self.fix_all_code_action(&params, FixKind::SAFE_FIX)?);
            }
        }
        Ok(code_actions.into_iter().map(CodeActionResponse::CodeAction).collect())
    }

    /// Lint a file with the current linter
    /// - If the file is not lintable or ignored, an empty vector is returned
    fn run_diagnostic(&self, document: TextDocument) -> DiagnosticResult {
        self.run_file(&document).map(|(diagnostics, _)| Some(diagnostics))
    }

    fn run_diagnostic_on_change(&self, document: TextDocument) -> DiagnosticResult {
        if self.options.run != Run::OnType {
            return Ok(None);
        }
        self.run_diagnostic(document)
    }

    fn run_diagnostic_on_save(&self, document: TextDocument) -> DiagnosticResult {
        if self.options.run != Run::OnSave {
            return Ok(None);
        }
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
    pub fn new(
        scope: Arc<ServerScope>,
        baseline: Result<Option<Baseline>, String>,
        options: Arc<ServerOptions>,
    ) -> Self {
        Self {
            scope,
            baseline,
            options,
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
                code_action_kinds: Some(vec![
                    CodeActionKind::QuickFix,
                    CODE_ACTION_KIND_SOURCE_FIX_ALL_ROBUSTA,
                    CODE_ACTION_KIND_SOURCE_FIX_ALL_UNSAFE_ROBUSTA,
                    CodeActionKind::SourceFixAll,
                ]),
                ..Default::default()
            }));

        capabilities.execute_command_provider = Some(ExecuteCommandOptions {
            commands: vec![FIX_ALL_COMMAND_ID.to_string()],
            work_done_progress_options: WorkDoneProgressOptions::default(),
        });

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

    fn lint_pass<'a>(&'a self, linter: &'a Linter) -> LintPass<'a> {
        let RunOptions { report_unused_suppressions, .. } = self.scope.run_options();
        LintPass {
            linter,
            options: LintOptions {
                report_unused_suppressions: self
                    .options
                    .unused_suppressions
                    .map_or(report_unused_suppressions, RuleSeverityConfig::severity),
                with_ignore_fixes: true,
                timings: None,
            },
            allocator_pool: &self.allocator_pool,
            unfixed_rules: &[],
        }
    }

    fn fix_all_code_action(
        &self,
        params: &CodeActionParams,
        fix_kind: FixKind,
    ) -> Result<Option<CodeAction>, String> {
        let edit = self.fix_all(&params.document, fix_kind)?;
        Ok(edit.map(|edit| {
            let edit = params.document.workspace_edit(vec![edit], params.versioned_edits);
            apply_all_fix_code_action(edit, fix_kind)
        }))
    }

    /// The edit that makes the fixes of a fix run, or `None` if there is nothing to fix, the
    /// options do not permit `fix_kind`, or the edit would make the file fail its baseline.
    fn fix_all(
        &self,
        document: &TextDocument,
        fix_kind: FixKind,
    ) -> Result<Option<TextEdit>, String> {
        if !FixKind::from(self.options.fix_kind).can_apply(fix_kind) {
            return Ok(None);
        }
        let Some(file) = self.scope.select(document.uri, SelectionFeatures::LINT)? else {
            return Ok(None);
        };
        let (Some(linter), Ok(baseline)) = (file.linter(), &self.baseline) else {
            return Ok(None);
        };

        let source_text = read_text(document, &file.path)?;
        // A fix run lowers the allowances of the errors it fixes, which an edit cannot do.
        let mut unfixed_rules =
            baseline.as_ref().map_or_default(|baseline| baseline.allowed_rules(&file.path));
        unfixed_rules.extend(self.options.rules_customization.unfixed_rules());
        let pass = LintPass { unfixed_rules: &unfixed_rules, ..self.lint_pass(linter) };
        let result = lint_text(&source_text, pass).and_then(|found| {
            let fixed =
                transform_lint_source(&file.display_path, &source_text, &found, pass, fix_kind)?;
            Ok(fixed.filter(|fixed| {
                !baseline.as_ref().is_some_and(|baseline| {
                    baseline.is_broken_by(&file.path, &found, &fixed.diagnostics)
                })
            }))
        });
        match result {
            Ok(fixed) => Ok(fixed
                .filter(|fixed| fixed.code != *source_text)
                .map(|fixed| minimal_text_edit(&source_text, &fixed.code))),
            Err(FileFailure::Rejected { .. }) => Ok(None),
            Err(FileFailure::Tool { message }) => Err(message),
        }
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
        let result = match (file.linter(), &self.baseline) {
            (Some(linter), Ok(baseline)) => {
                lint_text(&source_text, self.lint_pass(linter)).map(|mut found| {
                    let applied = baseline
                        .as_ref()
                        .and_then(|baseline| baseline.apply(&file.path, &mut found));
                    let (obsolete, hidden) =
                        applied.map_or_default(|(record, hidden)| (record.diagnostics(), hidden));
                    (obsolete, found, hidden)
                })
            }
            // `robusta lint` reports no findings without its configuration or its baseline.
            _ => check_syntax(&source_text, &self.allocator_pool).map(|()| Default::default()),
        };
        let (errors, mut found, mut hidden) = match result {
            Ok(diagnostics) => diagnostics,
            Err(FileFailure::Rejected { errors, .. }) => (errors, Vec::new(), Vec::new()),
            Err(FileFailure::Tool { message }) => return Err(message),
        };
        let rules_customization = &self.options.rules_customization;
        found.retain(|finding| rules_customization.shows(finding));
        hidden.retain(|finding| rules_customization.shows(finding));
        // `LineIndex` is only created if it's needed
        if errors.is_empty() && found.is_empty() && hidden.is_empty() {
            return Ok(Default::default());
        }

        let line_index = LineIndex::new(&source_text);
        let mut diagnostics = errors
            .iter()
            .map(|message| message_to_lsp_diagnostic(message, uri, &line_index))
            .chain(found.iter().map(|finding| {
                let severity = rules_customization.severity(finding);
                finding_to_lsp_diagnostic(finding, severity, uri, &line_index)
            }))
            .chain(hidden.iter().map(|message| {
                hidden_message_to_lsp_diagnostic(message.diagnostic(), uri, &line_index)
            }))
            .collect::<Vec<_>>();
        diagnostics.append(&mut generate_inverted_diagnostics(&diagnostics, uri));
        let code_actions = found
            .iter()
            .chain(&hidden)
            .filter_map(|message| {
                message_to_code_action(message, self.options.fix_kind.into(), &line_index)
            })
            .collect();
        Ok((diagnostics, code_actions))
    }
}

#[cfg(test)]
mod tests_builder {
    use robusta_language_server::{Capabilities, DiagnosticMode};
    use tower_lsp_server::gen_lsp_types::{CodeActionKind, CodeActionProvider, ServerCapabilities};

    use crate::lsp::server_linter::ServerLinter;

    #[test]
    fn test_server_capabilities_default_providers() {
        let mut capabilities = ServerCapabilities::default();
        ServerLinter::server_capabilities(&mut capabilities, &mut Capabilities::default());

        let Some(CodeActionProvider::CodeActionOptions(options)) =
            capabilities.code_action_provider
        else {
            panic!("expected code action provider options");
        };
        let kinds = options.code_action_kinds.unwrap();
        assert_eq!(
            kinds.iter().map(CodeActionKind::as_str).collect::<Vec<_>>(),
            ["quickfix", "source.fixAll.robusta", "source.fixAllUnsafe.robusta", "source.fixAll"]
        );
        assert_eq!(capabilities.execute_command_provider.unwrap().commands, ["robusta.fixAll"]);
    }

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
    use robusta_language_server::{ExecuteCommandParams, LanguageId, TextDocument, Tool};
    use serde_json::json;
    use tower_lsp_server::{
        gen_lsp_types::{CodeActionKind, MessageType, Position, Range, Uri},
        jsonrpc::ErrorCode,
    };

    use crate::lsp::{server_tool::ServerTool, tester::Tester};

    /// How many diagnostics a finding, a semantic error at two places and a syntax error get.
    fn diagnostic_counts(tool: &ServerTool, uri: &Uri) -> [usize; 3] {
        [
            "import java.util.List;\n\nclass Example {}\n",
            "class Example { int field; int field; }\n",
            "class Example { int; }\n",
        ]
        .map(|text| {
            let document = TextDocument::new(uri, LanguageId::default(), Some(text.into()));
            tool.run_diagnostic(document).unwrap().unwrap().len()
        })
    }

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
            let document = TextDocument::new(&uri, LanguageId::default(), None);
            Tester::get_code_actions(&tool, document, Range::new(start, end), only).len()
        };

        // The finding is `List`, at 17 to 21 in the first line.
        let [start, inside, end] = [17, 19, 21].map(|character| Position::new(0, character));
        for position in [start, inside, end] {
            assert_eq!(count(position, position, None), 2, "{position:?}");
        }
        assert_eq!(count(Position::new(0, 0), Position::new(0, 16), None), 0);
        assert_eq!(count(Position::new(1, 0), Position::new(9, 0), None), 0);

        assert_eq!(count(start, end, Some(vec![CodeActionKind::QuickFix])), 2);
        assert_eq!(count(start, end, Some(vec![CodeActionKind::SourceOrganizeImports])), 0);
    }

    #[test]
    fn test_fix_all_of_the_requested_kind() {
        let tester = Tester::new("fixtures/lsp/unsafe_fix");
        let tool = tester.create_tool();
        let uri = tester.get_file_uri("UnsafeFix.java");
        // The first import has a safe fix and the second an unsafe one.
        let text =
            "import java.util.List;\nimport /* comment */ java.util.Map;\n\nclass UnsafeFix {}\n";
        let kinds = |only: &[&'static str]| {
            let document = TextDocument::new(&uri, LanguageId::default(), Some(text.into()));
            let only = only.iter().map(|&kind| CodeActionKind::from(kind)).collect();
            // Before both findings, which a source action fixes all the same.
            let actions = Tester::get_code_actions(&tool, document, Range::default(), Some(only));
            actions
                .into_iter()
                .map(|action| (action.kind.unwrap().as_str().to_owned(), action.is_preferred))
                .collect::<Vec<_>>()
        };
        let safe = || ("source.fixAll.robusta".to_owned(), Some(true));
        let fix_all_unsafe = || ("source.fixAllUnsafe.robusta".to_owned(), Some(false));

        for only in ["source", "source.fixAll", "source.fixAll.robusta"] {
            assert_eq!(kinds(&[only]), [safe()], "{only}");
        }
        assert_eq!(kinds(&["source.fixAllUnsafe.robusta"]), [fix_all_unsafe()]);
        for only in ["source.fix", "source.fixAll.other", "source.fixAllUnsafe", "quickfix"] {
            assert_eq!(kinds(&[only]), [], "{only}");
        }
        assert_eq!(
            kinds(&["source.fixAllUnsafe.robusta", "source.fixAll.robusta", "source.fixAll"]),
            [fix_all_unsafe(), safe()]
        );
    }

    #[test]
    fn test_fix_all_keeps_the_baseline() {
        let tester = Tester::new("fixtures/lsp/fix_all_baseline");
        let tool = tester.create_tool();
        // Two unused imports are allowed.
        let uri = tester.get_file_uri("Counted.java");
        // The lines that the edit removes text from.
        let edited_lines = |imports: &str, class: &str| {
            let text = format!("{imports}{class}\n");
            let document = TextDocument::new(&uri, LanguageId::default(), Some(text.into()));
            let only = Some(vec!["source.fixAllUnsafe.robusta".into()]);
            let actions = Tester::get_code_actions(&tool, document, Range::default(), only);
            actions.into_iter().next().map(|action| {
                let changes = action.edit.unwrap().changes.unwrap();
                let [edit] = changes[&uri].as_slice() else { panic!("{changes:?}") };
                assert_eq!(edit.new_text, "");
                (edit.range.start.line, edit.range.end.line)
            })
        };
        let list = "import java.util.List;\n";
        let map = "import java.util.Map;\n";
        let set = "import java.util.Set;\n";
        let uses_list = "class A { List<String> a; }";

        // Removing the duplicates would leave one unused import.
        assert_eq!(edited_lines(&[list, map, list, map].concat(), uses_list), None);
        // Removing the local would leave three.
        let local = "class A { void a() { List<String> a = null; } }";
        assert_eq!(edited_lines(&[list, map, set].concat(), local), None);

        // The allowed errors stay while another rule is fixed.
        assert_eq!(edited_lines(&[map, set].concat(), "class A { ; }"), Some((2, 2)));
        assert_eq!(edited_lines(&[map, set].concat(), "class A {}"), None);
        // The count is exceeded before the fixes, and too high after them.
        assert_eq!(edited_lines(&[list, map, map, map].concat(), uses_list), Some((2, 4)));
    }

    #[test]
    fn test_execute_command() {
        let tester = Tester::new("fixtures/lsp/unused_import");
        let tool = tester.create_tool();
        let uri = tester.get_file_uri("UnusedImport.java");
        let execute = |command: &str, text: &str| {
            tool.execute_command(ExecuteCommandParams {
                command: command.to_owned(),
                document: TextDocument::new(&uri, LanguageId::default(), Some(text.into())),
                versioned_edits: false,
            })
        };

        let text = "import java.util.List;\nimport java.util.Map;\n\nclass UnusedImport {}\n";
        let document = TextDocument::new(&uri, LanguageId::default(), Some(text.into()));
        let only = Some(vec![CodeActionKind::SourceFixAll]);
        let actions = Tester::get_code_actions(&tool, document, Range::default(), only);
        assert_eq!(execute("robusta.fixAll", text), Ok(actions[0].edit.clone()));
        assert!(actions[0].edit.is_some());

        assert_eq!(execute("robusta.fixAll", "class UnusedImport {}\n"), Ok(None));
        assert_eq!(execute("robusta.fixAll", "class UnusedImport {\n"), Ok(None));
        assert_eq!(execute("robusta.other", text).unwrap_err().code, ErrorCode::InvalidParams);
    }

    #[test]
    fn test_code_actions_follow_the_text_in_the_editor() {
        let tester = Tester::new("fixtures/lsp/unused_import");
        let tool = tester.create_tool();
        let uri = tester.get_file_uri("UnusedImport.java");
        let range = Range::new(Position::new(0, 0), Position::new(9, 0));
        let titles = |text: &str| {
            let document = TextDocument::new(&uri, LanguageId::default(), Some(text.into()));
            let actions = Tester::get_code_actions(&tool, document, range, None);
            actions.into_iter().map(|action| action.title).collect::<Vec<_>>()
        };

        let linted = "import java.util.List;\n\nclass Example {}\n";
        tool.run_diagnostic(TextDocument::new(&uri, LanguageId::default(), Some(linted.into())))
            .unwrap();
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
        let diagnostics =
            tool.run_diagnostic(TextDocument::new(&uri, LanguageId::default(), content.clone()));
        assert_eq!(diagnostics.unwrap().unwrap().len(), 1);

        let uri = tester.get_file_uri("Example.txt");
        assert_eq!(
            tool.run_diagnostic(TextDocument::new(&uri, LanguageId::default(), content)),
            Ok(Some(vec![]))
        );
    }

    #[test]
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    fn test_root_in_another_case() {
        let tool = Tester::new("fixtures/lsp/ignore_patterns").create_tool();
        let tester = Tester::new("fixtures/LSP/Ignore_Patterns");
        for (file, expected) in [("Ignored.java", 0), ("nested/NotIgnored.java", 1)] {
            let uri = tester.get_file_uri(file);
            let diagnostics =
                tool.run_diagnostic(TextDocument::new(&uri, LanguageId::default(), None));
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
    fn test_options() {
        let options = json!({
            "fixKind": "safe",
            "rulesCustomization": {
                "unused-import": { "severity": "hint" },
                "redundant-semicolons": { "severity": "off" },
            },
            "unusedSuppressions": "deny",
        });
        Tester::with_options("fixtures/lsp/options", options)
            .test_and_snapshot_single_file("Options.java");
    }

    #[test]
    fn test_invalid_config() {
        for (root, files) in [
            (
                "invalid_config",
                [
                    ("Example.java", [0, 0, 1]),
                    ("nested/Example.java", [0, 0, 1]),
                    ("valid/Example.java", [1, 2, 1]),
                ],
            ),
            (
                "invalid_nested_config",
                [
                    ("nested/Example.java", [0, 0, 1]),
                    ("nested/deeper/Example.java", [0, 0, 1]),
                    ("Example.java", [1, 2, 1]),
                ],
            ),
        ] {
            let root = format!("fixtures/lsp/{root}");
            let tester = Tester::new(&root);
            let (tool, client_messages) = tester.build_tool();

            assert_eq!(client_messages.len(), 1);
            assert_eq!(client_messages[0].r#type, MessageType::Error);
            assert!(client_messages[0].message.contains("unknown field `unknown`"));

            for (file, expected) in files {
                let uri = tester.get_file_uri(file);
                assert_eq!(diagnostic_counts(&tool, &uri), expected, "{root}/{file}");
            }
        }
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
        let (tool, client_messages) = tester.build_tool();

        assert_eq!(client_messages.len(), 1);
        assert_eq!(client_messages[0].r#type, MessageType::Error);
        assert!(client_messages[0].message.starts_with("robusta-suppressions.json: "));

        let uri = tester.get_file_uri("Example.java");
        assert_eq!(diagnostic_counts(&tool, &uri), [0, 0, 1]);
    }
}
