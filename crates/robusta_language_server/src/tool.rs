use tower_lsp_server::gen_lsp_types::{Diagnostic, MessageType, ServerCapabilities, TextEdit, Uri};

use crate::{TextDocument, capabilities::Capabilities};

pub trait ToolBuilder: Send + Sync {
    /// Modify the server capabilities to include capabilities provided by this tool.
    fn server_capabilities(
        &self,
        _capabilities: &mut ServerCapabilities,
        _backend_capabilities: &mut Capabilities,
    ) {
    }

    /// Build a boxed instance of the tool for the given root URI.
    fn build(&self, root_uri: &Uri) -> ToolBuildResult;
}

/// The diagnostics of one document. `None` leaves the ones already shown in place.
pub type DiagnosticResult = Result<Option<Vec<Diagnostic>>, String>;

pub trait Tool: Send + Sync {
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
