use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use robusta_language_server::{
    Capabilities, ClientMessage, CodeActionParams, DiagnosticResult, ExecuteCommandParams,
    ResolvedPath, TextDocument, Tool, ToolBuildResult, ToolBuilder, WorkerScope,
    uri_utils::uri_to_file_path,
};
use robusta_linter::RunOptions;
use serde_json::Value;
use tower_lsp_server::{
    gen_lsp_types::{
        CodeActionResponse, MessageType, ServerCapabilities, TextEdit, Uri, WorkspaceEdit,
    },
    jsonrpc::Error,
};

use crate::{
    baseline::{Baseline, Mode},
    core::config::SelectionFeatures,
    lsp::{options::ServerOptions, server_formatter::ServerFormatter, server_linter::ServerLinter},
    utils::normalize_path,
    walk::{SelectedFile, SelectionScope},
};

pub struct ServerToolBuilder;

impl ServerToolBuilder {
    /// Creates a new `ServerTool` for the files that `scope` gives the root URI, with the options
    /// that the client sent for it.
    /// Returns a tuple containing the `ServerTool` instance and optional messages to be sent to the client.
    /// These messages will be used to inform about misconfiguration.
    ///
    /// # Panics
    /// Panics if the root URI cannot be converted to a file path.
    pub fn build(
        root_uri: &Uri,
        scope: WorkerScope,
        options: &Value,
    ) -> (ServerTool, Vec<ClientMessage>) {
        let options = Arc::new(ServerOptions::from(options));
        let root_path =
            normalize_path(uri_to_file_path(root_uri).expect("root URI must be a file path"));
        let (selection, mut errors) = SelectionScope::load_directory(
            root_path.clone(),
            scope == WorkerScope::WorkspaceFolder,
            &options.config_options(),
        );
        let scope = Arc::new(ServerScope {
            root_path: root_path.clone(),
            selection: Mutex::new(selection),
        });
        let formatter = options.format_enable.then(|| ServerFormatter::new(Arc::clone(&scope)));
        let linter = options.lint_enable.then(|| {
            let baseline = Baseline::load(root_path, Mode::Enforce);
            errors.extend(baseline.as_ref().err().cloned());
            ServerLinter::new(scope, baseline, Arc::clone(&options))
        });
        let client_messages = errors
            .into_iter()
            .map(|message| ClientMessage { message, r#type: MessageType::Error })
            .collect();
        (ServerTool { options, formatter, linter }, client_messages)
    }
}

impl ToolBuilder for ServerToolBuilder {
    fn server_capabilities(
        &self,
        capabilities: &mut ServerCapabilities,
        backend_capabilities: &mut Capabilities,
    ) {
        ServerFormatter::server_capabilities(capabilities);
        ServerLinter::server_capabilities(capabilities, backend_capabilities);
    }

    fn build(&self, root_uri: &Uri, scope: WorkerScope, options: Value) -> ToolBuildResult {
        let (tool, client_messages) = Self::build(root_uri, scope, &options);
        ToolBuildResult { tool: Box::new(tool), client_messages }
    }
}

/// The formatter and the linter of one root, each unless its options turn it off.
pub struct ServerTool {
    options: Arc<ServerOptions>,
    formatter: Option<ServerFormatter>,
    linter: Option<ServerLinter>,
}

impl Tool for ServerTool {
    fn needs_restart(&self, options: &Value) -> bool {
        *self.options != ServerOptions::from(options)
    }

    fn execute_command(
        &self,
        params: ExecuteCommandParams,
    ) -> Result<Option<WorkspaceEdit>, Error> {
        self.linter.as_ref().map_or(Ok(None), |linter| linter.execute_command(params))
    }

    fn get_code_actions_or_commands(
        &self,
        params: CodeActionParams,
    ) -> Result<Vec<CodeActionResponse>, String> {
        self.linter
            .as_ref()
            .map_or(Ok(vec![]), |linter| linter.get_code_actions_or_commands(params))
    }

    fn run_format(&self, document: TextDocument) -> Result<Vec<TextEdit>, String> {
        self.formatter.as_ref().map_or(Ok(vec![]), |formatter| formatter.run_format(document))
    }

    fn run_diagnostic(&self, document: TextDocument) -> DiagnosticResult {
        // An empty vector clears what an earlier linter showed.
        self.linter.as_ref().map_or(Ok(Some(vec![])), |linter| linter.run_diagnostic(document))
    }

    fn run_diagnostic_on_change(&self, document: TextDocument) -> DiagnosticResult {
        self.linter.as_ref().map_or(Ok(None), |linter| linter.run_diagnostic_on_change(document))
    }

    fn run_diagnostic_on_save(&self, document: TextDocument) -> DiagnosticResult {
        self.linter.as_ref().map_or(Ok(None), |linter| linter.run_diagnostic_on_save(document))
    }

    fn remove_uri_cache(&self, uri: &Uri) {
        if let Some(linter) = &self.linter {
            linter.remove_uri_cache(uri);
        }
    }
}

/// Selects files as a run in the root directory does.
pub struct ServerScope {
    root_path: PathBuf,
    selection: Mutex<SelectionScope>,
}

impl ServerScope {
    /// Select the file of `uri` for `features`, or `None` if the run does not process it.
    /// While its configuration is invalid, it has no options and no linter.
    pub fn select(
        &self,
        uri: &Uri,
        features: SelectionFeatures,
    ) -> Result<Option<SelectedFile>, String> {
        let Some(path) = self.path_below_root(uri) else { return Ok(None) };
        self.selection.lock().expect("no selection panicked").select_file(path, features)
    }

    /// The main configuration's run-wide options.
    pub fn run_options(&self) -> RunOptions {
        self.selection.lock().expect("no selection panicked").run_options()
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

/// The text that the editor holds, or that of the file at `path` if it is not open.
pub fn read_text<'a>(document: &'a TextDocument, path: &Path) -> Result<Cow<'a, str>, String> {
    match document.text.as_deref() {
        Some(text) => Ok(Cow::Borrowed(text)),
        None => std::fs::read_to_string(path)
            .map(Cow::Owned)
            .map_err(|e| format!("Failed to read file: {e}")),
    }
}
