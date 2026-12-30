use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Mutex;

use robusta_allocator::AllocatorPool;
use robusta_diagnostics::RobustaDiagnostic;
use robusta_language_server::{
    Capabilities, ClientMessage, DiagnosticMode, DiagnosticResult, LineIndex, ResolvedPath,
    TextDocument, Tool, ToolBuildResult, ToolBuilder, uri_utils::uri_to_file_path,
};
use robusta_linter::LintOptions;
use tower_lsp_server::gen_lsp_types::{
    Diagnostic, DiagnosticOptions, DiagnosticProvider, MessageType, ServerCapabilities, Uri,
};

use crate::{
    lsp::error_with_position::{generate_inverted_diagnostics, message_to_lsp_diagnostic},
    service::{FileFailure, LintPass, lint_text},
    utils::normalize_path,
    walk::SelectionScope,
};

pub struct ServerLinterBuilder;

impl ServerLinterBuilder {
    /// Creates a new `ServerLinter` for the files at and below the root URI.
    /// Returns a tuple containing the `ServerLinter` instance and optional messages to be sent to the client.
    /// These messages will be used to inform about misconfiguration.
    ///
    /// # Panics
    /// Panics if the root URI cannot be converted to a file path.
    pub fn build(root_uri: &Uri) -> (ServerLinter, Vec<ClientMessage>) {
        let root_path =
            normalize_path(uri_to_file_path(root_uri).expect("root URI must be a file path"));
        let (scope, client_messages) = match SelectionScope::load_directory(root_path.clone()) {
            Ok(scope) => (Some(Mutex::new(scope)), vec![]),
            Err(message) => (None, vec![ClientMessage { message, r#type: MessageType::Error }]),
        };
        let allocator_pool = AllocatorPool::new(1);
        (ServerLinter { root_path, scope, allocator_pool }, client_messages)
    }
}

impl ToolBuilder for ServerLinterBuilder {
    fn server_capabilities(
        &self,
        capabilities: &mut ServerCapabilities,
        backend_capabilities: &mut Capabilities,
    ) {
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

    fn build(&self, root_uri: &Uri) -> ToolBuildResult {
        let (tool, client_messages) = Self::build(root_uri);
        ToolBuildResult { tool: Box::new(tool), client_messages }
    }
}

pub struct ServerLinter {
    root_path: PathBuf,
    /// `None` if the main configuration is invalid, which leaves no file to lint.
    scope: Option<Mutex<SelectionScope>>,
    allocator_pool: AllocatorPool,
}

impl Tool for ServerLinter {
    /// Lint a file with the current linter
    /// - If the file is not lintable or ignored, an empty vector is returned
    fn run_diagnostic(&self, document: TextDocument) -> DiagnosticResult {
        self.run_file(document.uri, document.text.as_deref()).map(Some)
    }

    fn run_diagnostic_on_change(&self, document: TextDocument) -> DiagnosticResult {
        self.run_diagnostic(document)
    }
}

impl ServerLinter {
    /// Lint a single file, returning an empty diagnostics list if the file is ignored.
    fn run_file(&self, uri: &Uri, content: Option<&str>) -> Result<Vec<Diagnostic>, String> {
        let (Some(scope), Some(path)) = (&self.scope, self.path_below_root(uri)) else {
            return Ok(Vec::new());
        };

        let (selected, run_options) = {
            let mut scope = scope.lock().expect("no selection panicked");
            (scope.select_linter(&path), scope.run_options())
        };
        let linter = match selected {
            Ok(Some(linter)) => linter,
            // The client has shown a configuration's error once.
            Ok(None) | Err(None) => return Ok(Vec::new()),
            Err(Some(message)) => return Err(message),
        };

        let source_text = match content {
            Some(content) => Cow::Borrowed(content),
            None => Cow::Owned(
                std::fs::read_to_string(&path).map_err(|e| format!("Failed to read file: {e}"))?,
            ),
        };
        let pass = LintPass {
            linter: &linter,
            options: LintOptions {
                report_unused_suppressions: run_options.report_unused_suppressions,
                timings: None,
            },
            allocator_pool: &self.allocator_pool,
        };
        let messages: Vec<RobustaDiagnostic> = match lint_text(&source_text, pass) {
            Ok(found) => found.into_iter().map(RobustaDiagnostic::from).collect(),
            Err(FileFailure::Rejected { errors, .. }) => errors,
            Err(FileFailure::Tool { message }) => return Err(message),
        };
        // `LineIndex` is only created if it's needed
        if messages.is_empty() {
            return Ok(Vec::new());
        }

        let line_index = LineIndex::new(&source_text);
        let mut diagnostics = messages
            .iter()
            .map(|message| message_to_lsp_diagnostic(message, uri, &line_index))
            .collect::<Vec<_>>();
        diagnostics.append(&mut generate_inverted_diagnostics(&diagnostics, uri));
        Ok(diagnostics)
    }

    /// The path of `uri`, spelled so that it starts with the root path.
    ///
    /// An editor can write the root in another case in a file's URI.
    fn path_below_root(&self, uri: &Uri) -> Option<PathBuf> {
        let path = normalize_path(uri_to_file_path(uri)?);
        if path.starts_with(&self.root_path) {
            return Some(path);
        }
        let directory = ResolvedPath::from(path.parent()?.to_path_buf());
        let root = ResolvedPath::from(self.root_path.clone());
        let directory = directory.as_path().strip_prefix(root.as_path()).ok()?;
        Some(self.root_path.join(directory).join(path.file_name()?))
    }
}

#[cfg(test)]
mod tests_builder {
    use robusta_language_server::{Capabilities, DiagnosticMode, ToolBuilder};
    use tower_lsp_server::gen_lsp_types::ServerCapabilities;

    use crate::lsp::server_linter::ServerLinterBuilder;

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
            ServerLinterBuilder.server_capabilities(&mut server_capabilities, &mut capabilities);

            let offers_pull = server_capabilities.diagnostic_provider.is_some();
            assert_eq!(offers_pull, expected == DiagnosticMode::Pull);
            assert_eq!(capabilities.diagnostic_mode, expected);
        }
    }
}

#[cfg(test)]
mod test {
    use robusta_language_server::{TextDocument, Tool};
    use tower_lsp_server::gen_lsp_types::MessageType;

    use crate::lsp::{server_linter::ServerLinterBuilder, tester::Tester};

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

    /// The ignored file is not in the repository, so linting it would fail to read it.
    #[test]
    fn test_gitignore() {
        Tester::new("fixtures/lsp/gitignore")
            .test_and_snapshot_multiple_file(&["build/Ignored.java", "src/NotIgnored.java"]);
    }

    #[test]
    fn test_not_a_java_file() {
        let tester = Tester::new("fixtures/lsp/unused_import");
        let linter = tester.create_linter();
        let content = Some("import java.util.List;\n\nclass Example {}\n".into());

        let uri = tester.get_file_uri("Example.java");
        let diagnostics = linter.run_diagnostic(TextDocument::new(&uri, content.clone()));
        assert_eq!(diagnostics.unwrap().unwrap().len(), 1);

        let uri = tester.get_file_uri("Example.txt");
        assert_eq!(linter.run_diagnostic(TextDocument::new(&uri, content)), Ok(Some(vec![])));
    }

    #[test]
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    fn test_root_in_another_case() {
        let linter = Tester::new("fixtures/lsp/ignore_patterns").create_linter();
        let tester = Tester::new("fixtures/LSP/Ignore_Patterns");
        for (file, expected) in [("Ignored.java", 0), ("nested/NotIgnored.java", 1)] {
            let uri = tester.get_file_uri(file);
            let diagnostics = linter.run_diagnostic(TextDocument::new(&uri, None));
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
        let (linter, client_messages) = ServerLinterBuilder::build(&tester.get_root_uri());

        assert_eq!(client_messages.len(), 1);
        assert_eq!(client_messages[0].r#type, MessageType::Error);
        assert!(client_messages[0].message.contains("unknown field `unknown`"));

        let uri = tester.get_file_uri("Example.java");
        assert_eq!(linter.run_diagnostic(TextDocument::new(&uri, None)), Ok(Some(vec![])));
    }

    #[test]
    fn test_invalid_nested_config_reported_once() {
        let tester = Tester::new("fixtures/lsp/invalid_nested_config");
        let linter = tester.create_linter();
        let uri = tester.get_file_uri("nested/Example.java");

        let error = linter.run_diagnostic(TextDocument::new(&uri, None)).unwrap_err();
        assert!(error.contains("unknown field `unknown`"));
        assert_eq!(linter.run_diagnostic(TextDocument::new(&uri, None)), Ok(Some(vec![])));
    }
}
