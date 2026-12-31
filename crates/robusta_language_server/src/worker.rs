use std::sync::Arc;

use rustc_hash::FxHashSet;
use tokio::sync::{Mutex, RwLock};
use tower_lsp_server::{
    gen_lsp_types::{CodeActionResponse, TextEdit, Uri, WorkspaceEdit},
    jsonrpc::Error,
};

use crate::{
    CodeActionParams, ExecuteCommandParams, TextDocument,
    capabilities::DiagnosticMode,
    tool::{ClientMessage, DiagnosticResult, Tool, ToolBuilder},
};

/// Which files a worker's root directory makes it responsible for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkerScope {
    /// The files directly in a directory outside every workspace folder.
    Directory,
    /// The files at any depth in a workspace folder.
    WorkspaceFolder,
}

/// A worker that manages the individual tool for a specific workspace
/// and returns back the results of the running tool.
///
/// Each worker is responsible for a specific root URI and configures the tool's `cwd` to that root URI.
/// The [`WorkerManager`](crate::worker_manager::WorkerManager) is responsible to target the correct worker for a given file URI.
pub struct WorkspaceWorker {
    root_uri: Uri,
    scope: WorkerScope,
    tool: RwLock<Option<Box<dyn Tool>>>,
    builder: Arc<dyn ToolBuilder>,
    // Whether the client is in diagnostic pull mode / push mode, or not supporting diagnostics at all
    diagnostic_mode: DiagnosticMode,
    // Keep track of published diagnostics to clear them on shutdown (only in push mode)
    published_diagnostics: Mutex<FxHashSet<Uri>>,
}

impl WorkspaceWorker {
    /// Create a new workspace worker.
    /// This will not start any programs, use [`start_worker`](Self::start_worker) for that.
    pub fn new(
        root_uri: Uri,
        scope: WorkerScope,
        builder: Arc<dyn ToolBuilder>,
        diagnostic_mode: DiagnosticMode,
    ) -> Self {
        Self {
            root_uri,
            scope,
            tool: RwLock::new(None),
            builder,
            diagnostic_mode,
            published_diagnostics: Mutex::new(FxHashSet::default()),
        }
    }

    /// Get the root URI of the worker
    pub fn get_root_uri(&self) -> &Uri {
        &self.root_uri
    }

    pub fn scope(&self) -> WorkerScope {
        self.scope
    }

    /// Start the tool for the worker, in place of the one that runs.
    /// This should be called after the client has sent the workspace configuration.
    ///
    /// Returns messages to be sent to the client.
    pub async fn start_worker(&self, options: serde_json::Value) -> Vec<ClientMessage> {
        let result = self.builder.build(&self.root_uri, self.scope, options);
        *self.tool.write().await = Some(result.tool);
        result.client_messages
    }

    /// Check if the worker needs to be initialized with options
    pub async fn needs_init_options(&self) -> bool {
        self.tool.read().await.is_none()
    }

    /// Handle server configuration changes from the client.
    ///
    /// Returns the messages of the new tool, or `None` if the running one keeps its options.
    pub async fn did_change_configuration(
        &self,
        options: serde_json::Value,
    ) -> Option<Vec<ClientMessage>> {
        if self.tool.read().await.as_ref().is_some_and(|tool| !tool.needs_restart(&options)) {
            return None;
        }
        Some(self.start_worker(options).await)
    }

    /// Common aggregator for tool-provided diagnostics.
    async fn collect_diagnostics_with<F>(
        &self,
        document: TextDocument<'_>,
        run: F,
    ) -> DiagnosticResult
    where
        F: Fn(&dyn Tool, TextDocument) -> DiagnosticResult,
    {
        let uri = document.uri;
        let diagnostics = match self.tool.read().await.as_deref() {
            Some(tool) => run(tool, document)?,
            None => None,
        };

        // In push mode, keep track of published diagnostics to clear them on shutdown
        if self.diagnostic_mode == DiagnosticMode::Push && diagnostics.is_some() {
            self.published_diagnostics.lock().await.insert(uri.clone());
        }

        Ok(diagnostics)
    }

    /// Run the tool to collect diagnostics.
    ///
    /// # Errors
    /// When calling `Tool::run_diagnostic` results into an error.
    pub async fn run_diagnostic(&self, document: TextDocument<'_>) -> DiagnosticResult {
        self.collect_diagnostics_with(document, |tool, document| tool.run_diagnostic(document))
            .await
    }

    /// Run the tool to collect diagnostics on change.
    ///
    /// # Errors
    /// When calling `Tool::run_diagnostic_on_change` results into an error.
    pub async fn run_diagnostic_on_change(&self, document: TextDocument<'_>) -> DiagnosticResult {
        self.collect_diagnostics_with(document, |tool, document| {
            tool.run_diagnostic_on_change(document)
        })
        .await
    }

    /// Run the tool to collect diagnostics on save.
    ///
    /// # Errors
    /// When calling `Tool::run_diagnostic_on_save` results into an error.
    pub async fn run_diagnostic_on_save(&self, document: TextDocument<'_>) -> DiagnosticResult {
        self.collect_diagnostics_with(document, |tool, document| {
            tool.run_diagnostic_on_save(document)
        })
        .await
    }

    /// Format a file with the tool.
    /// - If the file is not formattable or is ignored, an empty vector is returned
    /// - If the file is formattable, but no changes are made, an empty vector is returned
    ///
    /// # Errors
    /// When calling `Tool::run_format` results into an error.
    pub async fn format_file(&self, document: TextDocument<'_>) -> Result<Vec<TextEdit>, String> {
        match self.tool.read().await.as_deref() {
            Some(tool) => tool.run_format(document),
            None => Ok(Vec::new()),
        }
    }

    /// Get code actions or commands for the given request.
    ///
    /// # Errors
    /// When calling `Tool::get_code_actions_or_commands` results into an error.
    pub async fn get_code_actions_or_commands(
        &self,
        params: CodeActionParams<'_>,
    ) -> Result<Vec<CodeActionResponse>, String> {
        match self.tool.read().await.as_deref() {
            Some(tool) => tool.get_code_actions_or_commands(params),
            None => Ok(Vec::new()),
        }
    }

    /// Execute a command for its document, and return the edit that it asks for.
    ///
    /// # Errors
    /// When calling `Tool::execute_command` results into an error.
    pub async fn execute_command(
        &self,
        params: ExecuteCommandParams<'_>,
    ) -> Result<Option<WorkspaceEdit>, Error> {
        match self.tool.read().await.as_deref() {
            Some(tool) => tool.execute_command(params),
            None => Ok(None),
        }
    }

    /// Remove what the tool keeps for a file that is no longer open.
    pub async fn remove_uri_cache(&self, uri: &Uri) {
        if let Some(tool) = self.tool.read().await.as_deref() {
            tool.remove_uri_cache(uri);
        }
    }

    /// Shutdown the worker and return the URIs that need to have their diagnostics removed.
    pub async fn shutdown(&self) -> Vec<Uri> {
        self.published_diagnostics.lock().await.drain().collect()
    }
}
