use std::borrow::Cow;

use futures_util::future::join_all;
use serde_json::Value;
use tokio::sync::OnceCell;
use tower_lsp_server::{
    Client, LanguageServer,
    gen_lsp_types::{
        CodeActionParams, CodeActionResponse, ConfigurationItem, DidChangeConfigurationParams,
        DidChangeTextDocumentParams, DidChangeWatchedFilesParams, DidChangeWorkspaceFoldersParams,
        DidCloseTextDocumentParams, DidOpenTextDocumentParams, DidSaveTextDocumentParams,
        DocumentDiagnosticParams, DocumentDiagnosticReport, DocumentFormattingParams,
        ExecuteCommandParams, FullDocumentDiagnosticReport, InitializeParams, InitializeResult,
        InitializedParams, MessageType, RelatedFullDocumentDiagnosticReport, ServerInfo,
        TextDocumentContentChangeEvent, TextEdit, Unregistration, Uri, WorkspaceFolders,
    },
    jsonrpc::{Error, ErrorCode, Result},
};
use tracing::{debug, error, info, warn};

use crate::{
    ClientMessage, DiagnosticResult, LanguageId,
    capabilities::{Capabilities, DiagnosticMode, server_capabilities},
    file_system::LSPFileSystem,
    options::WorkspaceOption,
    tool_params::CommandArgs,
    worker::WorkerScope,
    worker_manager::WorkerManager,
};

/// The Backend implements the LanguageServer trait to handle LSP requests and notifications.
///
/// It manages multiple WorkspaceWorkers, each corresponding to a workspace folder, or to the
/// directory of an open file outside every workspace folder.
/// The Client will send requests and notifications to the Backend, which will delegate them to the appropriate WorkspaceWorker.
/// The Backend also manages the in-memory file system for open files.
///
/// A basic flow of an Editor and Server interaction is as follows:
/// - Editor sends `initialize` request with workspace folders and client capabilities.
/// - Server responds with its capabilities.
/// - Editor sends `initialized` notification.
/// - Editor sends `textDocument/didOpen`, `textDocument/didChange`, `textDocument/didSave`, and `textDocument/didClose` notifications.
/// - Editor sends `shutdown` request when the user closes the editor.
/// - Editor sends `exit` notification and the server exits.
///
/// Because `initialized` is a notification, the client will not wait for a response from the server.
/// Therefore, the server must be able to handle requests and notifications that may arrive directly after `initialized` notification,
/// such as `textDocument/didOpen`.
pub struct Backend {
    // The LSP client to communicate with the editor or IDE.
    client: Client,
    // Information about the server, such as name and version.
    // The client can use this information for display or logging purposes.
    server_info: ServerInfo,
    // Manages all WorkspaceWorkers for the language server.
    pub(crate) worker_manager: WorkerManager,
    // Capabilities of the language server, set once during `initialize` request.
    // Depending on the client capabilities, the server supports different capabilities.
    capabilities: OnceCell<Capabilities>,
    // A simple in-memory file system to store the content of open files.
    // The client will send the content of in-memory files on `textDocument/didOpen` and `textDocument/didChange`.
    file_system: LSPFileSystem,
    // Messages collected during `initialize` that must be deferred until `initialized`,
    // because the LSP spec forbids server-to-client communication before the initialize response is sent.
    pending_initialization_messages: OnceCell<Vec<ClientMessage>>,
}

impl LanguageServer for Backend {
    /// Initialize the language server with the given parameters.
    /// This method sets up capabilities and a worker for each workspace folder, and starts the
    /// workers if the client sent the configuration with initialization options.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#initialize>
    #[expect(deprecated)] // `params.root_uri` is deprecated, we are only falling back to it if no workspace folder is provided
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        // `initialization_options` can be anything, so we are requesting `workspace/configuration`
        // when there are no workspace options.
        let options = params
            .initialization_options
            .and_then(|options| serde_json::from_value::<Vec<WorkspaceOption>>(options).ok());

        let mut capabilities = Capabilities::from(params.capabilities);
        let mut server_capabilities = server_capabilities();
        self.worker_manager
            .read_tool_builder()
            .server_capabilities(&mut server_capabilities, &mut capabilities);

        info!("initialize: {options:?}");
        info!(
            "{} version: {}",
            self.server_info.name,
            self.server_info.version.as_deref().unwrap_or("unknown")
        );
        debug!("diagnostic model: {:?}", capabilities.diagnostic_mode);

        let root_uris: Vec<Uri> = if let Some(WorkspaceFolders::WorkspaceFolderList(folders)) =
            params.workspace_folders_initialize_params.workspace_folders
        {
            folders.into_iter().map(|folder| folder.uri).collect()
        // client sent deprecated root uri
        } else {
            params.root_uri.into_iter().collect()
        };
        WorkerManager::assert_workspaces_are_valid_paths(&root_uris)?;

        let workers = root_uris
            .into_iter()
            .map(|uri| self.worker_manager.create_worker(uri, capabilities.diagnostic_mode.clone()))
            .collect::<Vec<_>>();

        // Without the options, the workers start once the client has answered the request for them.
        if !capabilities.workspace_configuration || options.is_some() {
            let options = options.unwrap_or_default();
            let mut client_messages = vec![];
            for worker in &workers {
                let options = options
                    .iter()
                    .find(|option| worker.get_root_uri() == &option.workspace_uri)
                    .map_or_default(|option| option.options.clone());
                client_messages.extend(worker.start_worker(options).await);
            }
            let _ = self.pending_initialization_messages.set(client_messages);
        }
        self.worker_manager.add_workers(workers).await;

        self.capabilities.set(capabilities).map_err(|err| Error {
            code: ErrorCode::InternalError,
            message: Cow::Owned(err.to_string()),
            data: None,
        })?;

        Ok(InitializeResult {
            server_info: Some(self.server_info.clone()),
            capabilities: server_capabilities,
        })
    }

    /// It shows the messages of the workers that started during initialization, and starts the others
    /// with the configuration that it requests from the client. It also registers file watchers if
    /// the client supports it.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#initialized>
    async fn initialized(&self, _params: InitializedParams) {
        debug!("server initialized");

        let mut client_messages =
            self.pending_initialization_messages.get().cloned().unwrap_or_default();
        let (started, messages) = self.start_new_workers().await;
        client_messages.extend(messages);

        // A file can be opened before the worker of its folder starts.
        self.revalidate_diagnostics(&self.open_files_of(&started).await).await;
        self.send_client_messages(client_messages).await;
        self.update_watchers(vec![]).await;
    }

    /// This method clears all diagnostics and the in-memory file system.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#shutdown>
    async fn shutdown(&self) -> Result<()> {
        let clearing_diagnostics = self.worker_manager.stop_manager().await;
        self.clear_diagnostics(clearing_diagnostics).await;
        self.file_system.clear();

        Ok(())
    }

    /// This method updates the configuration of each workspace folder's worker, and restarts the
    /// worker if necessary. The file watchers follow the new configuration.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#workspace_didChangeConfiguration>
    async fn did_change_configuration(&self, params: DidChangeConfigurationParams) {
        let options = if let Ok(options) =
            serde_json::from_value::<Vec<WorkspaceOption>>(params.settings)
        {
            options
        } else if self.capabilities().workspace_configuration {
            let workers = self.worker_manager.read_workers().await;
            let root_uris = workers
                .iter()
                .filter(|worker| worker.scope() == WorkerScope::WorkspaceFolder)
                .map(|worker| worker.get_root_uri().clone())
                .collect();
            drop(workers);
            self.request_workspace_configuration(root_uris).await
        } else {
            warn!(
                "could not update the configuration for a worker. Send a custom configuration with `workspace/didChangeConfiguration` or support `workspace/configuration`."
            );
            return;
        };

        let (restarted, client_messages) = self.change_workspace_options(options).await;
        self.revalidate_diagnostics(&self.open_files_of(&restarted).await).await;
        self.send_client_messages(client_messages).await;
        self.update_watchers(vec![]).await;
    }

    /// This notification is sent when a file that a tool reads changes (example: `robusta.yaml`).
    /// The server will re-lint the affected files and send updated diagnostics.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#workspace_didChangeWatchedFiles>
    async fn did_change_watched_files(&self, params: DidChangeWatchedFilesParams) {
        let mut restarted = vec![];
        let mut client_messages = vec![];
        // A change can affect multiple workers, for example that of a shared configuration file.
        for worker in self.worker_manager.read_workers().await.iter() {
            if let Some(messages) = worker.did_change_watched_files(&params.changes).await {
                restarted.push(worker.get_root_uri().clone());
                client_messages.extend(messages);
            }
        }
        self.revalidate_diagnostics(&self.open_files_of(&restarted).await).await;
        self.send_client_messages(client_messages).await;
    }

    /// The server will start new workers for added workspace folders and stop and remove those
    /// of removed ones, including clearing their diagnostics and unregistering their file watchers.
    ///
    /// An open file can then belong to another worker, which provides its diagnostics anew.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#workspace_didChangeWorkspaceFolders>
    async fn did_change_workspace_folders(&self, params: DidChangeWorkspaceFoldersParams) {
        let diagnostic_mode = &self.capabilities().diagnostic_mode;

        let workers_to_shutdown = self
            .worker_manager
            .update_workspace_folders(&params.event.added, &params.event.removed)
            .await;
        let (clearing_diagnostics, removed_watchers) =
            WorkerManager::shutdown_workers(workers_to_shutdown).await;

        let new_workers = params
            .event
            .added
            .into_iter()
            .map(|folder| self.worker_manager.create_worker(folder.uri, diagnostic_mode.clone()))
            .collect();
        self.worker_manager.add_workers(new_workers).await;

        self.clear_diagnostics(clearing_diagnostics).await;

        let (_, mut client_messages) = self.start_new_workers().await;
        let open_uris = self.file_system.keys();
        for uri in &open_uris {
            client_messages.extend(
                self.worker_manager.ensure_worker_for_uri(uri, diagnostic_mode.clone()).await,
            );
        }
        self.revalidate_diagnostics(&open_uris).await;
        self.send_client_messages(client_messages).await;
        self.update_watchers(removed_watchers).await;
    }

    /// It will save the in-memory file content, if the client sent it.
    /// It will re-lint the file and send updated diagnostics, if necessary.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#textDocument_didSave>
    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        let uri = params.text_document.uri;
        if let Some(content) = params.text {
            self.file_system.set(uri.clone(), content);
        }

        if self.capabilities().diagnostic_mode == DiagnosticMode::Push {
            let Some(worker) = self.worker_manager.get_worker_for_uri(&uri).await else {
                return;
            };
            let result = worker.run_diagnostic_on_save(self.file_system.get_document(&uri)).await;
            self.publish_diagnostic_result(uri, result, None).await;
        }
    }

    /// It will update the in-memory file content.
    /// It will re-lint the file and send updated diagnostics, if necessary.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#textDocument_didChange>
    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let uri = params.text_document.text_document_identifier.uri;
        if let Some(content) =
            params.content_changes.into_iter().next().map(|c: TextDocumentContentChangeEvent| {
                match c {
                    TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(doc) => {
                        doc.text
                    }
                    TextDocumentContentChangeEvent::TextDocumentContentChangePartial(partial) => {
                        partial.text
                    }
                }
            })
        {
            self.file_system.set_with_version(uri.clone(), params.text_document.version, content);
        }

        if self.capabilities().diagnostic_mode == DiagnosticMode::Push {
            let Some(worker) = self.worker_manager.get_worker_for_uri(&uri).await else {
                return;
            };
            let result = worker.run_diagnostic_on_change(self.file_system.get_document(&uri)).await;
            self.publish_diagnostic_result(uri, result, Some(params.text_document.version)).await;
        }
    }

    /// It will add the in-memory file content.
    /// It will lint the file and send diagnostics, if necessary.
    ///
    /// Outside every workspace folder, a new worker is created dynamically
    /// using the file's parent directory as the workspace root. A document that is
    /// not a file needs one only while no folder is open.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#textDocument_didOpen>
    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let uri = params.text_document.uri;
        self.file_system.set_with_language(
            uri.clone(),
            LanguageId::new(params.text_document.language_id.to_string()),
            params.text_document.version,
            params.text_document.text,
        );

        let diagnostic_mode = &self.capabilities().diagnostic_mode;
        let client_messages =
            self.worker_manager.ensure_worker_for_uri(&uri, diagnostic_mode.clone()).await;
        self.send_client_messages(client_messages).await;

        if *diagnostic_mode == DiagnosticMode::Push {
            self.run_and_publish_diagnostic(&uri, Some(params.text_document.version)).await;
        }
        self.update_watchers(vec![]).await;
    }

    /// It will remove the in-memory file content.
    ///
    /// Outside every workspace folder, the worker is shut down and removed
    /// when no other open file is in the closed file's directory.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#textDocument_didClose>
    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        let uri = &params.text_document.uri;
        self.file_system.remove(uri);
        if let Some(worker) = self.worker_manager.get_worker_for_uri(uri).await {
            worker.remove_uri_cache(uri).await;
        }

        let (clearing_diagnostics, removed_watchers) =
            self.worker_manager.try_shutdown_empty_directory(uri, &self.file_system.keys()).await;
        self.clear_diagnostics(clearing_diagnostics).await;
        self.update_watchers(removed_watchers).await;
    }

    /// It will return code actions or commands for the given range.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#textDocument_codeAction>
    async fn code_action(
        &self,
        params: CodeActionParams,
    ) -> Result<Option<Vec<CodeActionResponse>>> {
        let uri = &params.text_document.uri;
        let Some(worker) = self.worker_manager.get_worker_for_uri(uri).await else {
            return Ok(None);
        };

        let params = crate::CodeActionParams {
            document: self.file_system.get_document(uri),
            range: params.range,
            context: params.context,
            versioned_edits: self.capabilities().versioned_edits,
        };
        match worker.get_code_actions_or_commands(params).await {
            Ok(code_actions) => Ok((!code_actions.is_empty()).then_some(code_actions)),
            Err(err) => {
                error!("creating code actions for {uri} failed: {err}");
                Err(Error { code: ErrorCode::ServerError(1), message: Cow::Owned(err), data: None })
            }
        }
    }

    /// It will execute the given command for the document that its argument names.
    /// Currently, only the `fixAll` command is supported.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#workspace_executeCommand>
    async fn execute_command(&self, params: ExecuteCommandParams) -> Result<Option<Value>> {
        if !self.capabilities().workspace_apply_edit {
            return Err(Error::invalid_params("client does not support workspace apply edit"));
        }
        let CommandArgs { uri } = CommandArgs::try_from(params.arguments.unwrap_or_default())
            .map_err(Error::invalid_params)?;

        // Release the worker before the request to the client, to avoid blocking writers.
        let edit = {
            let Some(worker) = self.worker_manager.get_worker_for_uri(&uri).await else {
                return Ok(None);
            };
            let params = crate::ExecuteCommandParams {
                command: params.command,
                document: self.file_system.get_document(&uri),
                versioned_edits: self.capabilities().versioned_edits,
            };
            worker.execute_command(params).await.inspect_err(|err| {
                error!("executing a command for {uri} failed: {err}");
            })?
        };

        if let Some(edit) = edit {
            self.client.apply_edit(edit).await?;
        }

        Ok(None)
    }

    async fn diagnostic(
        &self,
        params: DocumentDiagnosticParams,
    ) -> Result<DocumentDiagnosticReport> {
        let uri = &params.text_document.uri;
        // The client can request diagnostics even if the server wants to use push mode.
        // Some client will ignore the (not set) server diagnostic capability and still request diagnostics.
        let worker = if self.capabilities().diagnostic_mode == DiagnosticMode::Pull {
            self.worker_manager.get_worker_for_uri(uri).await
        } else {
            None
        };
        let diagnostics = match worker {
            Some(worker) => worker.run_diagnostic(self.file_system.get_document(uri)).await,
            None => Ok(None),
        };

        match diagnostics {
            Err(err) => {
                error!("running diagnostics for {uri} failed: {err}");
                Err(Error { code: ErrorCode::ServerError(1), message: Cow::Owned(err), data: None })
            }
            Ok(diagnostics) => Ok(DocumentDiagnosticReport::RelatedFullDocumentDiagnosticReport(
                RelatedFullDocumentDiagnosticReport {
                    full_document_diagnostic_report: FullDocumentDiagnosticReport {
                        items: diagnostics.unwrap_or_default(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )),
        }
    }

    /// It will return text edits to format the document, if formatting changes it.
    ///
    /// See: <https://microsoft.github.io/language-server-protocol/specifications/specification-current/#textDocument_formatting>
    async fn formatting(&self, params: DocumentFormattingParams) -> Result<Option<Vec<TextEdit>>> {
        let uri = &params.text_document.uri;
        let Some(worker) = self.worker_manager.get_worker_for_uri(uri).await else {
            return Ok(None);
        };

        match worker.format_file(self.file_system.get_document(uri)).await {
            Ok(edits) => Ok((!edits.is_empty()).then_some(edits)),
            Err(err) => {
                error!("formatting {uri} failed: {err}");
                Err(Error { code: ErrorCode::ServerError(1), message: Cow::Owned(err), data: None })
            }
        }
    }
}

impl Backend {
    /// Create a new Backend with the given client.
    /// The Backend will manage multiple workers.
    /// It also holds the capabilities of the language server and an in-memory file system.
    /// The client is used to communicate with the LSP client.
    pub fn new(client: Client, server_info: ServerInfo, worker_manager: WorkerManager) -> Self {
        Self {
            client,
            server_info,
            worker_manager,
            capabilities: OnceCell::new(),
            file_system: LSPFileSystem::default(),
            pending_initialization_messages: OnceCell::new(),
        }
    }

    /// Get the capabilities of the language server.
    ///
    /// # Panics
    ///
    /// Panics if the capabilities have not been initialized.
    /// Which only happens if `initialize` request has not been processed yet.
    /// Because the client MUST wait for the server response,
    /// the capabilities will always be initialized before any other requests are handled.
    pub fn capabilities(&self) -> &Capabilities {
        self.capabilities.get().expect("capabilities not initialized")
    }

    /// Start the workers that have no options yet.
    /// Returns what [`change_workspace_options`](Self::change_workspace_options) does.
    async fn start_new_workers(&self) -> (Vec<Uri>, Vec<ClientMessage>) {
        let mut root_uris = vec![];
        for worker in self.worker_manager.read_workers().await.iter() {
            if worker.needs_init_options().await {
                root_uris.push(worker.get_root_uri().clone());
            }
        }
        let options = self.request_workspace_configuration(root_uris).await;
        self.change_workspace_options(options).await
    }

    /// Update the options of workspace folders.
    /// Returns the root URIs of the workers that started anew, and messages to be sent to the client.
    async fn change_workspace_options(
        &self,
        options: Vec<WorkspaceOption>,
    ) -> (Vec<Uri>, Vec<ClientMessage>) {
        let mut root_uris = vec![];
        let mut client_messages = vec![];
        let workers = self.worker_manager.read_workers().await;
        for WorkspaceOption { workspace_uri, options } in options {
            let Some(worker) = workers.iter().find(|worker| {
                worker.scope() == WorkerScope::WorkspaceFolder
                    && worker.get_root_uri() == &workspace_uri
            }) else {
                continue;
            };
            if let Some(messages) = worker.did_change_configuration(options).await {
                root_uris.push(workspace_uri);
                client_messages.extend(messages);
            }
        }
        (root_uris, client_messages)
    }

    /// Request the workspace configuration from the client
    /// and return the options for each workspace folder.
    /// They are null if the client does not support the request or fails to answer it.
    async fn request_workspace_configuration(&self, root_uris: Vec<Uri>) -> Vec<WorkspaceOption> {
        let mut configurations = vec![];
        if self.capabilities().workspace_configuration && !root_uris.is_empty() {
            let items = root_uris
                .iter()
                .map(|uri| ConfigurationItem {
                    scope_uri: Some(uri.clone()),
                    section: Some("robusta_language_server".into()),
                })
                .collect();
            match self.client.configuration(items).await {
                Ok(response) => configurations = response,
                Err(err) => warn!("requesting workspace/configuration failed: {err}"),
            }
        }
        let mut configurations = configurations.into_iter();
        root_uris
            .into_iter()
            .map(|workspace_uri| WorkspaceOption {
                workspace_uri,
                options: configurations.next().unwrap_or_default(),
            })
            .collect()
    }

    /// Unregister `removed` file watchers, and register those that the running tools need.
    async fn update_watchers(&self, mut removed: Vec<Unregistration>) {
        if !self.capabilities().dynamic_watchers {
            return;
        }
        let mut added = vec![];
        for worker in self.worker_manager.read_workers().await.iter() {
            let (unregistration, registration) = worker.update_watchers().await;
            removed.extend(unregistration);
            added.extend(registration);
        }

        if !removed.is_empty()
            && let Err(err) = self.client.unregister_capability(removed).await
        {
            warn!("sending unregisterCapability.didChangeWatchedFiles failed: {err}");
        }
        if !added.is_empty()
            && let Err(err) = self.client.register_capability(added).await
        {
            warn!("sending registerCapability.didChangeWatchedFiles failed: {err}");
        }
    }

    /// The open files that the workers with the given root URIs are responsible for.
    async fn open_files_of(&self, root_uris: &[Uri]) -> Vec<Uri> {
        let mut files = vec![];
        for uri in self.file_system.keys() {
            if let Some(worker) = self.worker_manager.get_worker_for_uri(&uri).await
                && root_uris.contains(worker.get_root_uri())
            {
                files.push(uri);
            }
        }
        files
    }

    /// Provide the diagnostics of open files anew.
    async fn revalidate_diagnostics(&self, open_uris: &[Uri]) {
        match self.capabilities().diagnostic_mode {
            DiagnosticMode::Push => {
                for uri in open_uris {
                    self.run_and_publish_diagnostic(uri, None).await;
                }
            }
            DiagnosticMode::Pull if !open_uris.is_empty() => self.spawn_diagnostic_refresh(),
            DiagnosticMode::Pull | DiagnosticMode::None => {}
        }
    }

    /// Ask the client to refresh pull diagnostics, without awaiting its reply
    /// inside the calling handler.
    ///
    /// `workspace/diagnostic/refresh` is a server-to-client *request*: the
    /// client may do arbitrary work before responding — typically re-pulling
    /// `textDocument/diagnostic` from this very server. Awaiting the reply
    /// inside a notification handler therefore pins one of the transport's
    /// concurrency slots (4 by default in tower-lsp-server) for the whole
    /// round-trip. Once every slot is pinned this way, the server can no
    /// longer service the diagnostic pulls the client is waiting on before it
    /// replies: a circular wait with no timeout and no recovery. The refresh
    /// is advisory and nothing depends on its result beyond logging, so it is
    /// detached instead.
    fn spawn_diagnostic_refresh(&self) {
        let client = self.client.clone();
        tokio::spawn(async move {
            if let Err(err) = client.workspace_diagnostic_refresh().await {
                warn!("sending workspace/diagnostic/refresh failed: {err}");
            }
        });
    }

    /// Lint an open file and publish its diagnostics.
    async fn run_and_publish_diagnostic(&self, uri: &Uri, version: Option<i32>) {
        let Some(worker) = self.worker_manager.get_worker_for_uri(uri).await else {
            return;
        };
        let result = worker.run_diagnostic(self.file_system.get_document(uri)).await;
        self.publish_diagnostic_result(uri.clone(), result, version).await;
    }

    /// Publish what a worker found for a file, or show the client why it failed.
    async fn publish_diagnostic_result(
        &self,
        uri: Uri,
        result: DiagnosticResult,
        version: Option<i32>,
    ) {
        match result {
            Err(err) => {
                error!("running diagnostics for {uri} failed: {err}");
                self.client.show_message(MessageType::Error, err).await;
            }
            Ok(Some(diagnostics)) => {
                self.client.publish_diagnostics(uri, diagnostics, version).await;
            }
            Ok(None) => {}
        }
    }

    async fn clear_diagnostics(&self, uris: Vec<Uri>) {
        join_all(uris.into_iter().map(|uri| self.client.publish_diagnostics(uri, vec![], None)))
            .await;
    }

    /// Send multiple messages to the client, if any.
    /// Will cap the number of messages to 5, to avoid flooding the client.
    async fn send_client_messages(&self, messages: Vec<ClientMessage>) {
        // Log every message before limiting what is shown in the client. In particular, this
        // ensures messages omitted by the client-facing cap remain available on LSP stderr.
        for message in &messages {
            match message.r#type {
                MessageType::Error => error!("{}", message.message),
                MessageType::Warning => warn!("{}", message.message),
                MessageType::Info => info!("{}", message.message),
                MessageType::Log => debug!("{}", message.message),
                message_type => warn!(?message_type, "{}", message.message),
            }
        }

        let max_messages = 5;
        let messages_to_send = if messages.len() > max_messages {
            let extra_message = ClientMessage {
                r#type: MessageType::Warning,
                message: format!(
                    "{} more messages not shown. See LSP logs for details.",
                    messages.len() - max_messages + 1
                ),
            };
            let mut messages_to_send =
                messages.into_iter().take(max_messages - 1).collect::<Vec<_>>();
            messages_to_send.push(extra_message);
            messages_to_send
        } else {
            messages
        };

        join_all(
            messages_to_send
                .into_iter()
                .map(|message| self.client.show_message(message.r#type, message.message)),
        )
        .await;
    }
}
