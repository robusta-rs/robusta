use tower_lsp_server::{
    gen_lsp_types::{
        CodeActionResponse, Diagnostic, MessageType, Pattern, ServerCapabilities, TextEdit, Uri,
        WorkspaceEdit,
    },
    jsonrpc::{Error, ErrorCode},
};

use crate::{
    CodeActionParams, ExecuteCommandParams, TextDocument, WorkerScope, capabilities::Capabilities,
};

pub trait ToolBuilder: Send + Sync {
    /// Modify the server capabilities to include capabilities provided by this tool.
    fn server_capabilities(
        &self,
        _capabilities: &mut ServerCapabilities,
        _backend_capabilities: &mut Capabilities,
    ) {
    }

    /// Build a boxed instance of the tool for the files that `scope` gives the root URI.
    /// The client sent `options` for the root URI, or they are null.
    fn build(
        &self,
        root_uri: &Uri,
        scope: WorkerScope,
        options: serde_json::Value,
    ) -> ToolBuildResult;
}

/// The diagnostics of one document. `None` leaves the ones already shown in place.
pub type DiagnosticResult = Result<Option<Vec<Diagnostic>>, String>;

pub trait Tool: Send + Sync {
    /// Whether the tool must be built again for the options that the client sent.
    fn needs_restart(&self, _options: &serde_json::Value) -> bool {
        true
    }

    /// Get the file watcher patterns for this tool.
    /// These patterns will be used to watch for file changes relevant to the tool.
    fn get_watcher_patterns(&self) -> Vec<Pattern> {
        Vec::new()
    }

    /// Whether the tool must be built again after a change of the given file.
    ///
    /// The given URI may not match the watch patterns or may be irrelevant for the workspace.
    fn is_affected_by(&self, _changed_uri: &Uri) -> bool {
        false
    }

    /// Tries to execute the given command for its document.
    /// If the command is recognized and executed it can return:
    /// - `Ok(Some(WorkspaceEdit))` if the command was executed successfully and produced a workspace edit.
    /// - `Ok(None)` if the command was executed successfully but did not produce any workspace edit.
    ///
    /// # Errors
    /// Return [`ErrorCode::InvalidParams`] when the command is not recognized, and another error
    /// when executing it fails.
    fn execute_command(
        &self,
        _params: ExecuteCommandParams,
    ) -> Result<Option<WorkspaceEdit>, Error> {
        Err(Error::new(ErrorCode::InvalidParams))
    }

    /// Get code actions or commands provided by this tool.
    /// The tool should filter the code actions based on the requested range.
    /// The context can be used to further filter the code actions,
    /// for example by the `only` field which indicates that only code actions of certain kinds are requested.
    ///
    /// # Errors
    /// Return [`Err`] when an error occurs; an ignored document has no actions.
    fn get_code_actions_or_commands(
        &self,
        _params: CodeActionParams,
    ) -> Result<Vec<CodeActionResponse>, String> {
        Ok(Vec::new())
    }

    /// Format the given text document.
    ///
    /// Without `document.text`, implementors read the file from disk.
    ///
    /// # Errors
    /// Return [`Err`] when an error occurs; an ignored document has no edits.
    fn run_format(&self, _document: TextDocument) -> Result<Vec<TextEdit>, String> {
        Ok(Vec::new())
    }

    /// Run diagnostics on the given text document.
    ///
    /// Without `document.text`, implementors read the file from disk.
    ///
    /// # Errors
    /// Return [`Err`] when an error occurs; an ignored document has an empty vector.
    fn run_diagnostic(&self, _document: TextDocument) -> DiagnosticResult {
        Ok(None)
    }

    /// Run diagnostics on save for the given text document.
    ///
    /// # Errors
    /// See [`run_diagnostic`](Self::run_diagnostic).
    fn run_diagnostic_on_save(&self, _document: TextDocument) -> DiagnosticResult {
        Ok(None)
    }

    /// Run diagnostics on change for the given text document.
    ///
    /// # Errors
    /// See [`run_diagnostic`](Self::run_diagnostic).
    fn run_diagnostic_on_change(&self, _document: TextDocument) -> DiagnosticResult {
        Ok(None)
    }

    /// Remove internal cache for the given URI, if any.
    fn remove_uri_cache(&self, _uri: &Uri) {
        // Default implementation does nothing.
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientMessage {
    /// The message to be sent to the client.
    pub message: String,
    /// The type of message to be sent to the client (e.g., error, warning).
    pub r#type: MessageType,
}

pub struct ToolBuildResult {
    pub tool: Box<dyn Tool>,
    /// Errors and warnings met while building the tool, to be shown by the client.
    pub client_messages: Vec<ClientMessage>,
}
