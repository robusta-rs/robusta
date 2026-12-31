use std::{collections::VecDeque, sync::Arc};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tower_lsp_server::{
    Client, Server,
    gen_lsp_types::*,
    jsonrpc::{Error, ErrorCode, Id, Request, Response},
};

use crate::{
    DiagnosticMode, TextDocument, Tool, ToolBuildResult, ToolBuilder, WorkerManager, WorkerScope,
    backend::Backend,
    build_lsp_service,
    tool::{ClientMessage, DiagnosticResult},
    worker::WorkspaceWorker,
};

#[derive(Default)]
pub struct FakeToolBuilder {
    diagnostic_mode: DiagnosticMode,
    pub build_client_message: Vec<ClientMessage>,
}

impl FakeToolBuilder {
    pub fn new(diagnostic_mode: DiagnosticMode) -> Self {
        Self { diagnostic_mode, build_client_message: Vec::new() }
    }
}

impl ToolBuilder for FakeToolBuilder {
    fn build(&self, root_uri: &Uri, _scope: WorkerScope, options: Value) -> ToolBuildResult {
        ToolBuildResult {
            tool: Box::new(FakeTool { root_uri: root_uri.clone(), options }),
            client_messages: self.build_client_message.clone(),
        }
    }

    fn server_capabilities(
        &self,
        capabilities: &mut ServerCapabilities,
        backend_capabilities: &mut crate::Capabilities,
    ) {
        backend_capabilities.diagnostic_mode = self.diagnostic_mode.clone();

        // tell the client we support pull diagnostics
        capabilities.diagnostic_provider =
            if backend_capabilities.diagnostic_mode == DiagnosticMode::Pull {
                Some(DiagnosticProvider::DiagnosticOptions(DiagnosticOptions::default()))
            } else {
                None
            };
    }
}

pub struct FakeTool {
    root_uri: Uri,
    options: Value,
}

const WORKSPACE: &str = "file:///path/to/workspace";

const NESTED_WORKSPACE: &str = "file:///path/to/workspace/nested";

const FAKE_COMMAND: &str = "fake.command";

impl Tool for FakeTool {
    fn needs_restart(&self, options: &Value) -> bool {
        self.options != *options
    }

    fn get_watcher_patterns(&self) -> Vec<Pattern> {
        match self.options.get("watch") {
            Some(patterns) => serde_json::from_value(patterns.clone()).unwrap(),
            None => vec!["**/fake.config".to_string()],
        }
    }

    fn is_affected_by(&self, changed_uri: &Uri) -> bool {
        changed_uri.0 == format!("{}/tool.config", self.root_uri)
    }

    fn execute_command(
        &self,
        params: crate::ExecuteCommandParams,
    ) -> Result<Option<WorkspaceEdit>, Error> {
        if params.command != FAKE_COMMAND {
            return Err(Error::new(ErrorCode::InvalidParams));
        }
        if !params.document.uri.0.ends_with("command.config") {
            return Ok(None);
        }

        let text = params.document.text.as_deref().unwrap_or("<no content>");
        let edit = TextEdit::new(Range::default(), format!("{}: {text}", self.root_uri));
        Ok(Some(params.document.workspace_edit(vec![edit], params.versioned_edits)))
    }

    fn get_code_actions_or_commands(
        &self,
        params: crate::CodeActionParams,
    ) -> Result<Vec<CodeActionResponse>, String> {
        if params.document.uri.0.ends_with("error.config") {
            return Err("Fake code action error".to_string());
        }
        if !params.document.uri.0.ends_with("code_action.config") {
            return Ok(vec![]);
        }

        let text = params.document.text.as_deref().unwrap_or("<no content>");
        Ok(vec![CodeActionResponse::CodeAction(CodeAction {
            title: "Code Action title".to_string(),
            kind: Some(CodeActionKind::QuickFix),
            edit: Some(params.document.workspace_edit(
                vec![TextEdit::new(params.range, text.to_string())],
                params.versioned_edits,
            )),
            ..Default::default()
        })])
    }

    fn run_format(&self, document: TextDocument) -> Result<Vec<TextEdit>, String> {
        if document.uri.0.ends_with("error.config") {
            return Err("Fake format error".to_string());
        }
        if !document.uri.0.ends_with("format.config") {
            return Ok(vec![]);
        }

        let text = document.text.as_deref().unwrap_or("<no content>");
        Ok(vec![TextEdit::new(Range::default(), format!("{}: {text}", self.root_uri))])
    }

    fn run_diagnostic(&self, document: TextDocument) -> DiagnosticResult {
        if document.uri.0.ends_with("error.config") {
            return Err("Fake diagnostic error".to_string());
        }
        if !document.uri.0.ends_with("diagnostics.config") {
            return Ok(None);
        }

        let text = document.text.as_deref().unwrap_or("<no content>");
        let options =
            if self.options.is_null() { String::new() } else { format!(" with {}", self.options) };
        Ok(Some(vec![Diagnostic {
            message: Message::String(format!("{}: {text}{options}", self.root_uri)),
            ..Default::default()
        }]))
    }

    fn run_diagnostic_on_change(&self, document: TextDocument) -> DiagnosticResult {
        // For this fake tool, we use the same logic as run_diagnostic
        self.run_diagnostic(document)
    }

    fn run_diagnostic_on_save(&self, document: TextDocument) -> DiagnosticResult {
        // For this fake tool, we use the same logic as run_diagnostic
        self.run_diagnostic(document)
    }
}

// A test server that can send requests and receive responses.
struct TestServer {
    req_stream: DuplexStream,
    res_stream: DuplexStream,
    responses: VecDeque<String>,
    response_buffer: Vec<u8>,
}

impl TestServer {
    fn new<F>(init: F) -> Self
    where
        F: FnOnce(Client) -> Backend,
    {
        async fn test_workers_handler(
            service: &Backend,
            _params: Value,
        ) -> Result<Value, tower_lsp_server::jsonrpc::Error> {
            let workers = service.worker_manager.read_workers().await;
            Ok(json!(workers.iter().map(WorkspaceWorker::get_root_uri).collect::<Vec<_>>()))
        }

        let (req_client, req_server) = tokio::io::duplex(1024);
        let (res_server, res_client) = tokio::io::duplex(1024);

        let (service, socket) =
            build_lsp_service(init).custom_method("test/workers", test_workers_handler).finish();

        tokio::spawn(Server::new(req_server, res_server, socket).serve(service));

        Self {
            req_stream: req_client,
            res_stream: res_client,
            responses: VecDeque::new(),
            response_buffer: Vec::new(),
        }
    }

    fn encode(payload: &str) -> String {
        format!("Content-Length: {}\r\n\r\n{}", payload.len(), payload)
    }

    fn decode(buffer: &mut Vec<u8>) -> Vec<String> {
        let mut ret = Vec::new();

        while !buffer.is_empty() {
            let Some(p) = buffer.windows(4).position(|window| window == b"\r\n\r\n") else {
                break;
            };

            let header = std::str::from_utf8(&buffer[..p + 4]).unwrap();
            let len =
                header.strip_prefix("Content-Length: ").unwrap().strip_suffix("\r\n\r\n").unwrap();
            let len: usize = len.parse().unwrap();
            let body_start = p + 4;
            let body_end = body_start + len;
            if buffer.len() < body_end {
                break;
            }

            let body = String::from_utf8(buffer[body_start..body_end].to_vec()).unwrap();
            ret.push(body);
            buffer.drain(..body_end);
        }

        ret
    }

    async fn read_more_messages(&mut self) {
        let mut buf = vec![0; 1024];
        let n = self.res_stream.read(&mut buf).await.unwrap();
        assert_ne!(n, 0);
        self.response_buffer.extend_from_slice(&buf[..n]);
        for x in Self::decode(&mut self.response_buffer) {
            self.responses.push_front(x);
        }
    }

    async fn read_until_message(&mut self) {
        while self.responses.is_empty() {
            self.read_more_messages().await;
        }
    }

    async fn send_request(&mut self, req: Request) {
        let req = serde_json::to_string(&req).unwrap();
        let req = Self::encode(&req);
        self.req_stream.write_all(req.as_bytes()).await.unwrap();
    }

    async fn send_ack(&mut self, id: &Id) {
        self.send_response(Response::from_ok(id.clone(), None::<serde_json::Value>.into())).await;
    }

    async fn send_response(&mut self, res: Response) {
        let req = serde_json::to_string(&res).unwrap();
        let req = Self::encode(&req);
        self.req_stream.write_all(req.as_bytes()).await.unwrap();
    }

    async fn recv_response(&mut self) -> Response {
        if self.responses.is_empty() {
            self.read_until_message().await;
        }
        let res = self.responses.pop_back().unwrap();
        serde_json::from_str(&res).unwrap()
    }

    async fn recv_notification(&mut self) -> Request {
        let mut skipped_responses = Vec::new();
        loop {
            self.read_until_message().await;

            let res = self.responses.pop_back().unwrap();
            let val: serde_json::Value = serde_json::from_str(&res).unwrap();
            if val.get("method").is_some() {
                for response in skipped_responses.into_iter().rev() {
                    self.responses.push_back(response);
                }
                return serde_json::from_value(val).unwrap();
            }

            skipped_responses.push(res);
        }
    }

    /// Creates a new TestServer and performs the initialize and initialized sequence.
    /// The `init` closure is used to create the LanguageServer instance.
    async fn new_initialized<F>(init: F, initialize: Request) -> Self
    where
        F: FnOnce(Client) -> Backend,
    {
        let mut server = Self::new(init);
        let initialize_id = initialize.id().cloned();
        // Send initialize request
        server.send_request(initialize).await;
        let initialize_response = server.recv_response().await;
        assert!(initialize_response.is_ok());
        assert_eq!(Some(initialize_response.id()), initialize_id.as_ref());

        // Send initialized notification
        server.send_request(initialized_notification()).await;

        server
    }

    async fn shutdown(&mut self, id: i64) {
        self.send_request(shutdown_request(id)).await;
        let shutdown_result = self.recv_response().await;
        assert!(shutdown_result.is_ok());
        assert_eq!(shutdown_result.id(), &Id::Number(id));
    }

    async fn shutdown_with_diagnostic_clear(&mut self, id: i64, uris_to_clear: Vec<Uri>) {
        self.send_request(shutdown_request(id)).await;

        for uri in uris_to_clear {
            let publish_diagnostics = self.recv_notification().await;
            assert_eq!(publish_diagnostics.method(), "textDocument/publishDiagnostics");
            let params: PublishDiagnosticsParams =
                serde_json::from_value(publish_diagnostics.params().unwrap().clone()).unwrap();
            assert_eq!(params.uri, uri);
            assert_eq!(params.diagnostics, []);
        }

        let shutdown_result = self.recv_response().await;
        assert!(shutdown_result.is_ok());
        assert_eq!(shutdown_result.id(), &Id::Number(id));
    }

    /// The root URIs of the server's workers. Also ensures that every notification sent before
    /// this request was processed.
    async fn workers(&mut self, id: i64) -> Vec<String> {
        self.send_request(Request::build("test/workers").id(id).params(json!(null)).finish()).await;
        let response = self.recv_response().await;
        assert_eq!(response.id(), &Id::Number(id));
        serde_json::from_value(response.result().unwrap().clone()).unwrap()
    }

    /// Receive the messages of the diagnostics published for `uri`.
    async fn recv_diagnostics(&mut self, uri: &str) -> Vec<Message> {
        let notification = self.recv_notification().await;
        assert_eq!(notification.method(), "textDocument/publishDiagnostics");
        let params: PublishDiagnosticsParams =
            serde_json::from_value(notification.params().unwrap().clone()).unwrap();
        assert_eq!(params.uri.to_string(), uri);
        params.diagnostics.into_iter().map(|diagnostic| diagnostic.message).collect()
    }
}

#[derive(Default)]
struct InitializeRequestOptions {
    apply_edit: bool,
    pull_mode: bool,
    versioned_edits: bool,
    workspace_folders: Option<Vec<WorkspaceFolder>>,
    root_uri: Option<Uri>,
    workspace_configuration: bool,
    dynamic_watchers: bool,
    initialization_options: Option<Value>,
}

fn initialize_request_workspace_folders(options: InitializeRequestOptions) -> Request {
    let params = InitializeParams {
        workspace_folders_initialize_params: WorkspaceFoldersInitializeParams {
            workspace_folders: options.workspace_folders.map(WorkspaceFolders::WorkspaceFolderList),
        },
        capabilities: ClientCapabilities {
            text_document: Some(TextDocumentClientCapabilities {
                diagnostic: if options.pull_mode {
                    Some(DiagnosticClientCapabilities::default())
                } else {
                    None
                },
                ..Default::default()
            }),
            workspace: Some(WorkspaceClientCapabilities {
                apply_edit: Some(options.apply_edit),
                workspace_edit: Some(WorkspaceEditClientCapabilities {
                    document_changes: Some(options.versioned_edits),
                    ..Default::default()
                }),
                diagnostics: Some(DiagnosticWorkspaceClientCapabilities {
                    refresh_support: Some(options.pull_mode),
                }),
                configuration: Some(options.workspace_configuration),
                did_change_watched_files: Some(DidChangeWatchedFilesClientCapabilities {
                    dynamic_registration: Some(options.dynamic_watchers),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
        #[expect(deprecated)]
        root_uri: options.root_uri,
        initialization_options: options.initialization_options,
        ..Default::default()
    };

    Request::build("initialize").params(json!(params)).id(1).finish()
}

fn workspace_folder(uri: &str) -> WorkspaceFolder {
    WorkspaceFolder { uri: Uri::from(uri), name: "workspace".to_string() }
}

fn initialize_request(mut options: InitializeRequestOptions) -> Request {
    options.workspace_folders = Some(vec![workspace_folder(WORKSPACE)]);

    initialize_request_workspace_folders(options)
}

fn initialized_notification() -> Request {
    let params = InitializedParams {};

    Request::build("initialized").params(json!(params)).finish()
}

fn shutdown_request(id: i64) -> Request {
    Request::build("shutdown").id(id).finish()
}

fn workspace_folders_changed(
    added: Vec<WorkspaceFolder>,
    removed: Vec<WorkspaceFolder>,
) -> Request {
    let params =
        DidChangeWorkspaceFoldersParams { event: WorkspaceFoldersChangeEvent { added, removed } };

    Request::build("workspace/didChangeWorkspaceFolders").params(json!(params)).finish()
}

/// Answer the request for the configuration of the workspace folders in `configurations`.
async fn response_to_configuration(server: &mut TestServer, configurations: &[(&str, Value)]) {
    let request = server.recv_notification().await;
    assert_eq!(request.method(), "workspace/configuration");
    let items = configurations
        .iter()
        .map(|(uri, _)| json!({ "scopeUri": uri, "section": "robusta_language_server" }))
        .collect::<Vec<_>>();
    assert_eq!(request.params(), Some(&json!({ "items": items })));

    let configurations = configurations.iter().map(|(_, options)| options).collect::<Vec<_>>();
    let response = Response::from_ok(request.id().unwrap().clone(), json!(configurations));
    server.send_response(response).await;
}

fn did_change_configuration(settings: Value) -> Request {
    Request::build("workspace/didChangeConfiguration")
        .params(json!(DidChangeConfigurationParams { settings }))
        .finish()
}

fn did_change_watched_files(uris: &[&str]) -> Request {
    let changes = uris
        .iter()
        .map(|uri| FileEvent { uri: Uri::from(*uri), kind: FileChangeType::Changed })
        .collect();

    Request::build("workspace/didChangeWatchedFiles")
        .params(json!(DidChangeWatchedFilesParams { changes }))
        .finish()
}

/// Receive a request that registers the file watchers of `workers`, each with its patterns.
async fn acknowledge_registrations(server: &mut TestServer, workers: &[(&str, &[&str])]) {
    let request = server.recv_notification().await;
    assert_eq!(request.method(), "client/registerCapability");
    let registrations = workers
        .iter()
        .map(|(root, patterns)| {
            let watchers = patterns
                .iter()
                .map(|pattern| {
                    let glob_pattern = if pattern.starts_with('/') {
                        json!(pattern)
                    } else {
                        json!({ "baseUri": root, "pattern": pattern })
                    };
                    json!({ "globPattern": glob_pattern, "kind": 7 })
                })
                .collect::<Vec<_>>();
            json!({
                "id": format!("watcher-{root}"),
                "method": "workspace/didChangeWatchedFiles",
                "registerOptions": { "watchers": watchers },
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(request.params(), Some(&json!({ "registrations": registrations })));
    server.send_ack(request.id().unwrap()).await;
}

/// Receive a request that unregisters the file watchers of the worker for `root`.
async fn acknowledge_unregistration(server: &mut TestServer, root: &str) {
    let request = server.recv_notification().await;
    assert_eq!(request.method(), "client/unregisterCapability");
    let unregistration = json!({
        "id": format!("watcher-{root}"),
        "method": "workspace/didChangeWatchedFiles",
    });
    assert_eq!(request.params(), Some(&json!({ "unregisterations": [unregistration] })));
    server.send_ack(request.id().unwrap()).await;
}

async fn acknowledge_diagnostic_refresh(server: &mut TestServer) {
    let diagnostic_refresh_request = server.recv_notification().await;
    assert_eq!(diagnostic_refresh_request.method(), "workspace/diagnostic/refresh");
    server.send_ack(diagnostic_refresh_request.id().unwrap()).await;
}

fn did_open(uri: &str, text: &str) -> Request {
    let params = DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: Uri::from(uri),
            language_id: LanguageKind::Java,
            version: 1,
            text: text.to_string(),
        },
    };

    Request::build("textDocument/didOpen").params(json!(params)).finish()
}

fn did_change(uri: &str, text: &str) -> Request {
    let params = DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier {
            text_document_identifier: TextDocumentIdentifier { uri: Uri::from(uri) },
            version: 2,
        },
        content_changes: vec![
            TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
                TextDocumentContentChangeWholeDocument { text: text.to_string() },
            ),
        ],
    };

    Request::build("textDocument/didChange").params(json!(params)).finish()
}

fn did_save(uri: &str, text: &str) -> Request {
    let params = DidSaveTextDocumentParams {
        text_document: TextDocumentIdentifier { uri: Uri::from(uri) },
        text: Some(text.to_string()),
    };

    Request::build("textDocument/didSave").params(json!(params)).finish()
}

fn did_close(uri: &str) -> Request {
    let params = DidCloseTextDocumentParams {
        text_document: TextDocumentIdentifier { uri: Uri::from(uri) },
    };

    Request::build("textDocument/didClose").params(json!(params)).finish()
}

fn diagnostic(id: i64, uri: &str) -> Request {
    let params = DocumentDiagnosticParams {
        text_document: TextDocumentIdentifier { uri: Uri::from(uri) },
        identifier: None,
        previous_result_id: None,
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };

    Request::build("textDocument/diagnostic").id(id).params(json!(params)).finish()
}

fn code_action(id: i64, uri: &str) -> Request {
    let params = CodeActionParams {
        text_document: TextDocumentIdentifier { uri: Uri::from(uri) },
        range: Range::default(),
        context: CodeActionContext::default(),
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };

    Request::build("textDocument/codeAction").id(id).params(json!(params)).finish()
}

fn execute_command(id: i64, command: &str, arguments: &[Value]) -> Request {
    Request::build("workspace/executeCommand")
        .id(id)
        .params(json!({ "command": command, "arguments": arguments }))
        .finish()
}

fn formatting(id: i64, uri: &str) -> Request {
    let params = DocumentFormattingParams {
        text_document: TextDocumentIdentifier { uri: Uri::from(uri) },
        options: FormattingOptions::default(),
        work_done_progress_params: WorkDoneProgressParams::default(),
    };

    Request::build("textDocument/formatting").id(id).params(json!(params)).finish()
}

fn create_backend(client: Client, builder: FakeToolBuilder) -> Backend {
    let server_info = ServerInfo { name: "robusta".to_owned(), version: Some("1.0.0".to_owned()) };
    Backend::new(client, server_info, WorkerManager::new(Arc::new(builder)))
}

mod test_suite {
    use tower_lsp_server::{
        gen_lsp_types::MessageType,
        jsonrpc::{Error, ErrorCode},
    };

    use super::*;

    fn fake_client_message() -> ClientMessage {
        ClientMessage {
            message: "Fake misconfiguration message".to_string(),
            r#type: MessageType::Warning,
        }
    }

    async fn new_push_server(initialize: Request) -> TestServer {
        TestServer::new_initialized(
            |client| create_backend(client, FakeToolBuilder::new(DiagnosticMode::Push)),
            initialize,
        )
        .await
    }

    #[tokio::test]
    async fn test_client_message_deferred_until_initialized() {
        let builder = FakeToolBuilder {
            build_client_message: vec![fake_client_message()],
            ..Default::default()
        };
        let mut server = TestServer::new(|client| create_backend(client, builder));

        // initialize: worker starts here, message must NOT be sent yet
        server.send_request(initialize_request(InitializeRequestOptions::default())).await;
        let initialize_result = server.recv_response().await;
        assert!(initialize_result.is_ok());

        // initialized: message must be sent now
        server.send_request(initialized_notification()).await;
        let show_message = server.recv_notification().await;
        assert_eq!(show_message.method(), "window/showMessage");
        let params = show_message.params().unwrap();
        assert_eq!(params["message"], "Fake misconfiguration message");

        server.shutdown(2).await;
    }

    #[tokio::test]
    async fn test_client_message_cap_max_messages() {
        let builder = FakeToolBuilder {
            build_client_message: (1..=6)
                .map(|index| ClientMessage {
                    message: format!("Fake misconfiguration message {index}"),
                    r#type: MessageType::Warning,
                })
                .collect(),
            ..Default::default()
        };
        let mut server = TestServer::new_initialized(
            |client| create_backend(client, builder),
            initialize_request(InitializeRequestOptions::default()),
        )
        .await;

        // initialized: messages are capped to 5 with the last one being an overflow warning
        for index in 1..=4 {
            let show_message = server.recv_notification().await;
            assert_eq!(show_message.method(), "window/showMessage");
            let params = show_message.params().unwrap();
            assert_eq!(params["message"], format!("Fake misconfiguration message {index}"));
            assert_eq!(params["type"], json!(MessageType::Warning));
        }

        let show_message = server.recv_notification().await;
        assert_eq!(show_message.method(), "window/showMessage");
        let params = show_message.params().unwrap();
        assert_eq!(params["message"], "2 more messages not shown. See LSP logs for details.");
        assert_eq!(params["type"], json!(MessageType::Warning));

        server.shutdown(2).await;
    }

    #[tokio::test]
    async fn test_basic_start_and_shutdown_flow() {
        let mut server =
            TestServer::new(|client| create_backend(client, FakeToolBuilder::default()));
        // initialize request
        server.send_request(initialize_request(InitializeRequestOptions::default())).await;
        let initialize_result = server.recv_response().await;

        assert!(initialize_result.is_ok());
        let initialize_result: InitializeResult =
            serde_json::from_value(initialize_result.result().unwrap().clone()).unwrap();

        assert_eq!((initialize_result.server_info.unwrap().name), "robusta");
        assert!(initialize_result.capabilities.text_document_sync.is_some());

        // initialized notification
        server.send_request(initialized_notification()).await;

        // shutdown request
        server.shutdown(2).await;

        // exit notification
        // is handled by the lsp service itself
    }

    #[tokio::test]
    async fn test_initialize_with_deprecated_root_uri() {
        let init_options =
            InitializeRequestOptions { root_uri: Some(Uri::from(WORKSPACE)), ..Default::default() };
        let mut server = new_push_server(initialize_request_workspace_folders(init_options)).await;

        assert_eq!(server.workers(2).await, [WORKSPACE]);

        server.shutdown(3).await;
    }

    #[tokio::test]
    async fn test_initialize_non_file_workspace_uri() {
        let init_options = InitializeRequestOptions {
            workspace_folders: Some(vec![workspace_folder("file://")]),
            ..Default::default()
        };

        let mut server =
            TestServer::new(|client| create_backend(client, FakeToolBuilder::default()));
        server.send_request(initialize_request_workspace_folders(init_options)).await;
        let initialize_response = server.recv_response().await;

        assert!(initialize_response.is_error());
        assert_eq!(
            *initialize_response.error().unwrap(),
            Error {
                code: ErrorCode::InvalidParams,
                message: "workspace URI is not a valid file path: file://".into(),
                data: None,
            }
        );
    }

    #[tokio::test]
    async fn test_started_worker_shows_client_message() {
        let builder = FakeToolBuilder {
            build_client_message: vec![fake_client_message()],
            ..Default::default()
        };
        let mut server = TestServer::new_initialized(
            |client| create_backend(client, builder),
            initialize_request(InitializeRequestOptions::default()),
        )
        .await;

        // Initial worker startup message is sent on initialized; consume it first.
        let show_message = server.recv_notification().await;
        assert_eq!(show_message.method(), "window/showMessage");

        server
            .send_request(workspace_folders_changed(
                vec![workspace_folder("file:///path/to/new_folder")],
                vec![],
            ))
            .await;

        // Adding a workspace starts a new worker and should surface its client message.
        let show_message = server.recv_notification().await;
        assert_eq!(show_message.method(), "window/showMessage");
        let params = show_message.params().unwrap();
        assert_eq!(params["message"], "Fake misconfiguration message");
        assert_eq!(params["type"], json!(MessageType::Warning));

        // So does the worker that starts anew with other options.
        let settings = json!([{ "workspaceUri": WORKSPACE, "options": { "key": 1 } }]);
        server.send_request(did_change_configuration(settings)).await;
        assert_eq!(server.recv_notification().await.method(), "window/showMessage");

        server.shutdown(4).await;
    }

    #[tokio::test]
    async fn test_diagnostic_on_open_change_and_save() {
        let mut server =
            new_push_server(initialize_request(InitializeRequestOptions::default())).await;
        let file = format!("{WORKSPACE}/diagnostics.config");

        for (notification, content) in [
            (did_open(&file, "opened"), "opened"),
            (did_change(&file, "changed"), "changed"),
            (did_save(&file, "saved"), "saved"),
        ] {
            server.send_request(notification).await;
            let expected = Message::String(format!("{WORKSPACE}: {content}"));
            assert_eq!(server.recv_diagnostics(&file).await, [expected]);
        }

        // The closed file stays in the workspace, and so do its diagnostics.
        server.send_request(did_close(&file)).await;
        server.shutdown_with_diagnostic_clear(4, vec![Uri::from(file.as_str())]).await;
    }

    #[tokio::test]
    async fn test_diagnostic_error_shows_client_message() {
        let mut server =
            new_push_server(initialize_request(InitializeRequestOptions::default())).await;

        server.send_request(did_open(&format!("{WORKSPACE}/error.config"), "some text")).await;
        let show_message = server.recv_notification().await;
        assert_eq!(show_message.method(), "window/showMessage");
        let params = show_message.params().unwrap();
        assert_eq!(params["message"], "Fake diagnostic error");
        assert_eq!(params["type"], json!(MessageType::Error));

        server.shutdown(2).await;
    }

    /// This test verifies that the tool is not requested to provide diagnostics,
    /// when it does not change diagnostics mode.
    #[tokio::test]
    async fn test_diagnostic_on_open_no_backend_capability() {
        let mut server = TestServer::new_initialized(
            |client| create_backend(client, FakeToolBuilder::new(DiagnosticMode::None)),
            initialize_request(InitializeRequestOptions::default()),
        )
        .await;

        let file = format!("{WORKSPACE}/diagnostics.config");
        server.send_request(did_open(&file, "some text")).await;

        server.shutdown(3).await;
    }

    #[tokio::test]
    async fn test_diagnostics_push_mode_request() {
        let mut server =
            new_push_server(initialize_request(InitializeRequestOptions::default())).await;

        let file = format!("{WORKSPACE}/diagnostics.config");
        server.send_request(diagnostic(3, &file)).await;

        let report = server.recv_response().await.result().unwrap().clone();
        assert_eq!(report["kind"], "full");
        assert_eq!(report["items"], json!([]));

        server.shutdown(4).await;
    }

    #[tokio::test]
    async fn test_diagnostics_pull_mode() {
        let init_options = InitializeRequestOptions { pull_mode: true, ..Default::default() };
        let mut server = TestServer::new_initialized(
            |client| create_backend(client, FakeToolBuilder::new(DiagnosticMode::Pull)),
            initialize_request(init_options),
        )
        .await;
        let file = format!("{WORKSPACE}/diagnostics.config");

        // Without an open document, the tool reads the file itself.
        server.send_request(diagnostic(2, &file)).await;
        let report = server.recv_response().await.result().unwrap().clone();
        assert_eq!(report["items"][0]["message"], format!("{WORKSPACE}: <no content>"));

        // No diagnostics are pushed.
        server.send_request(did_open(&file, "old text")).await;
        server.send_request(did_change(&file, "new text")).await;
        server.send_request(did_save(&file, "pull mode text")).await;

        server.send_request(diagnostic(3, &file)).await;
        let report = server.recv_response().await.result().unwrap().clone();
        assert_eq!(report["kind"], "full");
        assert_eq!(report["items"].as_array().unwrap().len(), 1);
        assert_eq!(report["items"][0]["message"], format!("{WORKSPACE}: pull mode text"));

        server.send_request(diagnostic(4, &format!("{WORKSPACE}/error.config"))).await;
        let response = server.recv_response().await;
        assert_eq!(response.error().unwrap().message, "Fake diagnostic error");

        // A file in an added folder has to be pulled again.
        server
            .send_request(workspace_folders_changed(
                vec![workspace_folder(NESTED_WORKSPACE)],
                vec![],
            ))
            .await;
        acknowledge_diagnostic_refresh(&mut server).await;

        server.shutdown(5).await;
    }

    #[tokio::test]
    async fn test_code_action_no_actions() {
        let mut server = TestServer::new_initialized(
            |client| create_backend(client, FakeToolBuilder::default()),
            initialize_request(InitializeRequestOptions::default()),
        )
        .await;

        // The tool has no actions for the first file, and no worker is responsible for the second.
        for file in [&format!("{WORKSPACE}/other.config"), "file:///other/code_action.config"] {
            server.send_request(code_action(2, file)).await;
            assert_eq!(server.recv_response().await.result(), Some(&Value::Null));
        }

        server.send_request(code_action(3, &format!("{WORKSPACE}/error.config"))).await;
        let response = server.recv_response().await;
        assert_eq!(response.error().unwrap().message, "Fake code action error");

        server.shutdown(4).await;
    }

    #[tokio::test]
    async fn test_code_action_edits_name_the_document_version() {
        let file = format!("{WORKSPACE}/code_action.config");
        for versioned_edits in [false, true] {
            let mut server = TestServer::new_initialized(
                |client| create_backend(client, FakeToolBuilder::default()),
                initialize_request(InitializeRequestOptions {
                    versioned_edits,
                    ..Default::default()
                }),
            )
            .await;

            // `did_open` reports version 1, `did_change` version 2 and `did_save` carries none.
            for (notification, version, text) in [
                (None, None, "<no content>"),
                (Some(did_open(&file, "opened")), Some(1), "opened"),
                (Some(did_change(&file, "changed")), Some(2), "changed"),
                (Some(did_save(&file, "saved")), Some(2), "saved"),
                (Some(did_close(&file)), None, "<no content>"),
            ] {
                if let Some(notification) = notification {
                    server.send_request(notification).await;
                }
                server.send_request(code_action(2, &file)).await;

                let edits = [TextEdit::new(Range::default(), text.to_string())];
                let expected = if versioned_edits {
                    let document = json!({ "uri": file, "version": version });
                    json!({ "documentChanges": [{ "textDocument": document, "edits": edits }] })
                } else {
                    json!({ "changes": { &file: edits } })
                };
                let response = server.recv_response().await;
                assert_eq!(response.result().unwrap()[0]["edit"], expected);
            }

            server.shutdown(3).await;
        }
    }

    #[tokio::test]
    async fn test_execute_command_with_apply_edit() {
        let folders = vec![workspace_folder(WORKSPACE), workspace_folder(NESTED_WORKSPACE)];
        let mut server = TestServer::new_initialized(
            |client| create_backend(client, FakeToolBuilder::default()),
            initialize_request_workspace_folders(InitializeRequestOptions {
                apply_edit: true,
                versioned_edits: true,
                workspace_folders: Some(folders),
                ..Default::default()
            }),
        )
        .await;

        // Only the most specific worker for the document executes the command.
        for root in [WORKSPACE, NESTED_WORKSPACE] {
            let file = format!("{root}/command.config");
            server.send_request(did_open(&file, "opened")).await;
            server.send_request(execute_command(2, FAKE_COMMAND, &[json!({ "uri": file })])).await;

            let apply_edit = server.recv_notification().await;
            assert_eq!(apply_edit.method(), "workspace/applyEdit");
            let edits = [TextEdit::new(Range::default(), format!("{root}: opened"))];
            let document = json!({ "uri": file, "version": 1 });
            assert_eq!(
                apply_edit.params().unwrap()["edit"],
                json!({ "documentChanges": [{ "textDocument": document, "edits": edits }] })
            );
            let result = json!({ "applied": true });
            server.send_response(Response::from_ok(apply_edit.id().unwrap().clone(), result)).await;

            let response = server.recv_response().await;
            assert_eq!(response.id(), &Id::Number(2));
            assert_eq!(response.result(), Some(&Value::Null));
        }

        server.shutdown(3).await;
    }

    #[tokio::test]
    async fn test_execute_command_with_no_edit() {
        let mut server = TestServer::new_initialized(
            |client| create_backend(client, FakeToolBuilder::default()),
            initialize_request(InitializeRequestOptions { apply_edit: true, ..Default::default() }),
        )
        .await;

        // The tool has no edit for the first file, and no worker is responsible for the second.
        for file in [&format!("{WORKSPACE}/other.config"), "file:///other/command.config"] {
            server.send_request(execute_command(2, FAKE_COMMAND, &[json!({ "uri": file })])).await;
            assert_eq!(server.recv_response().await.result(), Some(&Value::Null));
        }

        server.shutdown(3).await;
    }

    #[tokio::test]
    async fn test_execute_command_with_invalid_params() {
        let argument = json!({ "uri": format!("{WORKSPACE}/command.config") });
        for (apply_edit, command, arguments) in [
            (true, "invalid.command", vec![argument.clone()]),
            (true, FAKE_COMMAND, vec![]),
            (true, FAKE_COMMAND, vec![json!({ "path": "command.config" })]),
            (false, FAKE_COMMAND, vec![argument]),
        ] {
            let mut server = TestServer::new_initialized(
                |client| create_backend(client, FakeToolBuilder::default()),
                initialize_request(InitializeRequestOptions { apply_edit, ..Default::default() }),
            )
            .await;

            server.send_request(execute_command(2, command, &arguments)).await;
            let response = server.recv_response().await;
            assert_eq!(response.error().unwrap().code, ErrorCode::InvalidParams);

            server.shutdown(3).await;
        }
    }

    #[tokio::test]
    async fn test_formatting() {
        let mut server = TestServer::new_initialized(
            |client| create_backend(client, FakeToolBuilder::default()),
            initialize_request(InitializeRequestOptions::default()),
        )
        .await;
        let file = format!("{WORKSPACE}/format.config");
        let edits =
            |text: &str| json!([TextEdit::new(Range::default(), format!("{WORKSPACE}: {text}"))]);

        // Without an open document, the tool reads the file itself.
        server.send_request(formatting(2, &file)).await;
        assert_eq!(server.recv_response().await.result(), Some(&edits("<no content>")));

        server.send_request(did_open(&file, "opened")).await;
        server.send_request(did_change(&file, "changed")).await;
        server.send_request(formatting(3, &file)).await;
        assert_eq!(server.recv_response().await.result(), Some(&edits("changed")));

        // The tool has no edits for the first file, and no worker is responsible for the second.
        for file in [&format!("{WORKSPACE}/other.config"), "file:///other/format.config"] {
            server.send_request(formatting(4, file)).await;
            assert_eq!(server.recv_response().await.result(), Some(&Value::Null));
        }

        server.send_request(formatting(5, &format!("{WORKSPACE}/error.config"))).await;
        let response = server.recv_response().await;
        assert_eq!(response.error().unwrap().message, "Fake format error");

        server.shutdown(6).await;
    }

    #[tokio::test]
    async fn test_nested_workspace_added_and_removed() {
        let mut server =
            new_push_server(initialize_request(InitializeRequestOptions::default())).await;
        let file = format!("{NESTED_WORKSPACE}/diagnostics.config");
        server.send_request(did_open(&file, "text")).await;
        let expected = Message::String(format!("{WORKSPACE}: text"));
        assert_eq!(server.recv_diagnostics(&file).await, [expected]);

        server
            .send_request(workspace_folders_changed(
                vec![workspace_folder(NESTED_WORKSPACE)],
                vec![],
            ))
            .await;
        let expected = Message::String(format!("{NESTED_WORKSPACE}: text"));
        assert_eq!(server.recv_diagnostics(&file).await, [expected]);

        server
            .send_request(workspace_folders_changed(
                vec![],
                vec![workspace_folder(NESTED_WORKSPACE)],
            ))
            .await;
        assert_eq!(server.recv_diagnostics(&file).await, []);
        let expected = Message::String(format!("{WORKSPACE}: text"));
        assert_eq!(server.recv_diagnostics(&file).await, [expected]);

        server.shutdown_with_diagnostic_clear(4, vec![Uri::from(file.as_str())]).await;
    }

    // ── Options ───────────────────────────────────────────────────────────────
    mod options {
        use super::*;

        const OTHER_WORKSPACE: &str = "file:///path/to/other";

        fn two_workspaces(options: InitializeRequestOptions) -> Request {
            initialize_request_workspace_folders(InitializeRequestOptions {
                workspace_folders: Some(vec![
                    workspace_folder(WORKSPACE),
                    workspace_folder(OTHER_WORKSPACE),
                ]),
                ..options
            })
        }

        /// The message of the diagnostic that the tool of a workspace folder reports.
        fn message(workspace: &str, options: &Value) -> [Message; 1] {
            let options =
                if options.is_null() { String::new() } else { format!(" with {options}") };
            [Message::String(format!("{workspace}: text{options}"))]
        }

        fn files() -> [String; 2] {
            [WORKSPACE, OTHER_WORKSPACE].map(|uri| format!("{uri}/diagnostics.config"))
        }

        /// Open a file in both workspace folders, whose tools have the given options.
        async fn open_files(server: &mut TestServer, options: [&Value; 2]) {
            for ((file, workspace), options) in
                files().iter().zip([WORKSPACE, OTHER_WORKSPACE]).zip(options)
            {
                server.send_request(did_open(file, "text")).await;
                assert_eq!(server.recv_diagnostics(file).await, message(workspace, options));
            }
        }

        /// Shut down and check that no other diagnostics were published before.
        async fn shutdown(server: &mut TestServer) {
            server
                .shutdown_with_diagnostic_clear(
                    9,
                    files().iter().map(|file| Uri::from(file.as_str())).collect(),
                )
                .await;
        }

        #[tokio::test]
        async fn test_initialization_options() {
            // The folders of the options can have another order, and need not be all of them.
            let options = json!([
                { "workspaceUri": "file:///path/to/unknown", "options": { "key": 0 } },
                { "workspaceUri": OTHER_WORKSPACE, "options": { "key": 1 } },
            ]);
            // The client is not asked for the configuration that it has sent.
            let mut server = new_push_server(two_workspaces(InitializeRequestOptions {
                workspace_configuration: true,
                initialization_options: Some(options),
                ..Default::default()
            }))
            .await;

            open_files(&mut server, [&Value::Null, &json!({ "key": 1 })]).await;
            shutdown(&mut server).await;
        }

        #[tokio::test]
        async fn test_initialization_options_without_workspace_configuration() {
            // Something else than a list of workspace folders sets no options.
            let mut server = new_push_server(two_workspaces(InitializeRequestOptions {
                initialization_options: Some(json!({ "key": 1 })),
                ..Default::default()
            }))
            .await;

            open_files(&mut server, [&Value::Null; 2]).await;
            shutdown(&mut server).await;
        }

        #[tokio::test]
        async fn test_workspace_configuration_on_initialized() {
            let mut server = new_push_server(two_workspaces(InitializeRequestOptions {
                workspace_configuration: true,
                initialization_options: Some(json!({ "key": 1 })),
                ..Default::default()
            }))
            .await;

            // A file that opens before the client has answered shows its diagnostics afterwards.
            let request = server.recv_notification().await;
            let file = &files()[1];
            server.send_request(did_open(file, "text")).await;
            assert_eq!(server.workers(2).await, [WORKSPACE, OTHER_WORKSPACE]);
            let response =
                Response::from_ok(request.id().unwrap().clone(), json!([null, { "key": 1 }]));
            server.send_response(response).await;
            assert_eq!(
                server.recv_diagnostics(file).await,
                message(OTHER_WORKSPACE, &json!({ "key": 1 }))
            );

            server.shutdown_with_diagnostic_clear(3, vec![Uri::from(file.as_str())]).await;
        }

        #[tokio::test]
        async fn test_workspace_configuration_error() {
            let mut server = new_push_server(two_workspaces(InitializeRequestOptions {
                workspace_configuration: true,
                ..Default::default()
            }))
            .await;

            let request = server.recv_notification().await;
            assert_eq!(request.method(), "workspace/configuration");
            let id = request.id().unwrap().clone();
            server.send_response(Response::from_error(id, Error::internal_error())).await;

            // The workers start without options.
            for file in &files() {
                server.send_request(did_open(file, "text")).await;
            }
            for (file, workspace) in files().iter().zip([WORKSPACE, OTHER_WORKSPACE]) {
                assert_eq!(server.recv_diagnostics(file).await, message(workspace, &Value::Null));
            }
            shutdown(&mut server).await;
        }

        #[tokio::test]
        async fn test_workspace_added_configuration() {
            let mut server = new_push_server(initialize_request(InitializeRequestOptions {
                workspace_configuration: true,
                ..Default::default()
            }))
            .await;
            response_to_configuration(&mut server, &[(WORKSPACE, Value::Null)]).await;

            // Only the configuration of the added folder is requested.
            let options = json!({ "key": 1 });
            server
                .send_request(workspace_folders_changed(
                    vec![workspace_folder(OTHER_WORKSPACE)],
                    vec![],
                ))
                .await;
            response_to_configuration(&mut server, &[(OTHER_WORKSPACE, options.clone())]).await;

            open_files(&mut server, [&Value::Null, &options]).await;
            shutdown(&mut server).await;
        }

        #[tokio::test]
        async fn test_workspace_changes_before_its_configuration() {
            let mut server = new_push_server(initialize_request(InitializeRequestOptions {
                workspace_configuration: true,
                initialization_options: Some(json!([])),
                ..Default::default()
            }))
            .await;
            let add = || workspace_folders_changed(vec![workspace_folder(OTHER_WORKSPACE)], vec![]);
            let options = json!({ "key": 1 });

            // A file that opens before the client has answered belongs to the added folder.
            server.send_request(add()).await;
            let request = server.recv_notification().await;
            let file = &files()[1];
            server.send_request(did_open(file, "text")).await;
            assert_eq!(server.workers(2).await, [WORKSPACE, OTHER_WORKSPACE]);
            let id = request.id().unwrap().clone();
            server.send_response(Response::from_ok(id, json!([options]))).await;
            assert_eq!(server.recv_diagnostics(file).await, message(OTHER_WORKSPACE, &options));
            server.send_request(did_close(file)).await;

            // A folder that is removed before the client has answered stays removed.
            let remove =
                || workspace_folders_changed(vec![], vec![workspace_folder(OTHER_WORKSPACE)]);
            server.send_request(remove()).await;
            assert_eq!(server.recv_diagnostics(file).await, []);
            server.send_request(add()).await;
            let request = server.recv_notification().await;
            server.send_request(remove()).await;
            assert_eq!(server.workers(3).await, [WORKSPACE]);
            let id = request.id().unwrap().clone();
            server.send_response(Response::from_ok(id, json!([options]))).await;
            assert_eq!(server.workers(4).await, [WORKSPACE]);

            server.shutdown(5).await;
        }

        #[tokio::test]
        async fn test_did_change_configuration_passed() {
            let mut server =
                new_push_server(two_workspaces(InitializeRequestOptions::default())).await;
            open_files(&mut server, [&Value::Null; 2]).await;

            // Only the open files of the folder whose options changed are linted again.
            let options = json!({ "key": 1 });
            let settings = json!([
                { "workspaceUri": WORKSPACE, "options": null },
                { "workspaceUri": OTHER_WORKSPACE, "options": options },
            ]);
            let file = &files()[1];
            server.send_request(did_change_configuration(settings.clone())).await;
            assert_eq!(server.recv_diagnostics(file).await, message(OTHER_WORKSPACE, &options));

            // The same options again change nothing.
            server.send_request(did_change_configuration(settings)).await;
            shutdown(&mut server).await;
        }

        #[tokio::test]
        async fn test_did_change_configuration_requested() {
            let mut server = new_push_server(two_workspaces(InitializeRequestOptions {
                workspace_configuration: true,
                initialization_options: Some(json!([])),
                ..Default::default()
            }))
            .await;
            open_files(&mut server, [&Value::Null; 2]).await;

            let options = json!({ "key": 1 });
            server.send_request(did_change_configuration(Value::Null)).await;
            response_to_configuration(
                &mut server,
                &[(WORKSPACE, options.clone()), (OTHER_WORKSPACE, Value::Null)],
            )
            .await;
            assert_eq!(server.recv_diagnostics(&files()[0]).await, message(WORKSPACE, &options));
            shutdown(&mut server).await;
        }

        #[tokio::test]
        async fn test_did_change_configuration_unsupported() {
            let options = json!({ "key": 1 });
            let mut server = new_push_server(two_workspaces(InitializeRequestOptions {
                initialization_options: Some(
                    json!([{ "workspaceUri": WORKSPACE, "options": options }]),
                ),
                ..Default::default()
            }))
            .await;
            open_files(&mut server, [&options, &Value::Null]).await;

            // Without options and a way to request them, the folders keep theirs.
            server.send_request(did_change_configuration(Value::Null)).await;
            shutdown(&mut server).await;
        }

        #[tokio::test]
        async fn test_did_change_configuration_pull_mode() {
            let mut server = TestServer::new_initialized(
                |client| create_backend(client, FakeToolBuilder::new(DiagnosticMode::Pull)),
                two_workspaces(InitializeRequestOptions { pull_mode: true, ..Default::default() }),
            )
            .await;
            let file = &files()[0];
            server.send_request(did_open(file, "text")).await;

            let options = json!({ "key": 1 });
            let settings = json!([{ "workspaceUri": WORKSPACE, "options": options }]);
            server.send_request(did_change_configuration(settings)).await;
            acknowledge_diagnostic_refresh(&mut server).await;

            server.send_request(diagnostic(2, file)).await;
            let report = server.recv_response().await.result().unwrap().clone();
            let [expected] = message(WORKSPACE, &options);
            assert_eq!(report["items"][0]["message"], json!(expected));

            server.shutdown(3).await;
        }
    }

    // ── Watched files ─────────────────────────────────────────────────────────
    mod watched_files {
        use super::*;

        const DEFAULT_PATTERNS: &[&str] = &["**/fake.config"];

        async fn new_server(options: InitializeRequestOptions) -> TestServer {
            new_push_server(initialize_request(InitializeRequestOptions {
                dynamic_watchers: true,
                ..options
            }))
            .await
        }

        /// The options that make a tool have other patterns.
        fn watch(patterns: &[&str]) -> Value {
            json!({ "watch": patterns })
        }

        fn change_options(options: &Value) -> Request {
            did_change_configuration(json!([{ "workspaceUri": WORKSPACE, "options": options }]))
        }

        #[tokio::test]
        async fn test_watchers_follow_the_options() {
            let mut server = new_server(InitializeRequestOptions {
                workspace_configuration: true,
                ..Default::default()
            })
            .await;
            let patterns = ["fake.config"];
            response_to_configuration(&mut server, &[(WORKSPACE, watch(&patterns))]).await;
            acknowledge_registrations(&mut server, &[(WORKSPACE, &patterns)]).await;

            // The new tool has the same patterns.
            let mut options = watch(&patterns);
            options["key"] = json!(1);
            server.send_request(change_options(&options)).await;

            #[cfg(not(target_os = "windows"))] // the path is not absolute there
            let patterns = ["fake.config", "/path/to/shared/fake.config"];
            #[cfg(target_os = "windows")]
            let patterns = ["fake.config", "shared/fake.config"];
            server.send_request(change_options(&watch(&patterns))).await;
            acknowledge_unregistration(&mut server, WORKSPACE).await;
            acknowledge_registrations(&mut server, &[(WORKSPACE, &patterns)]).await;

            server.send_request(change_options(&watch(&[]))).await;
            acknowledge_unregistration(&mut server, WORKSPACE).await;

            server.send_request(change_options(&Value::Null)).await;
            acknowledge_registrations(&mut server, &[(WORKSPACE, DEFAULT_PATTERNS)]).await;

            server.shutdown(2).await;
        }

        #[tokio::test]
        async fn test_watchers_follow_the_workspace_folders() {
            let mut server = new_server(InitializeRequestOptions::default()).await;
            acknowledge_registrations(&mut server, &[(WORKSPACE, DEFAULT_PATTERNS)]).await;

            let [added, removed] =
                [NESTED_WORKSPACE, WORKSPACE].map(|uri| vec![workspace_folder(uri)]);
            server.send_request(workspace_folders_changed(added, removed)).await;
            acknowledge_unregistration(&mut server, WORKSPACE).await;
            acknowledge_registrations(&mut server, &[(NESTED_WORKSPACE, DEFAULT_PATTERNS)]).await;

            server.shutdown(2).await;
        }

        #[tokio::test]
        #[cfg(not(target_os = "windows"))] // the parent directory of a non-windows path has another URI there
        async fn test_watchers_outside_workspace_folders() {
            let mut server = new_server(InitializeRequestOptions::default()).await;
            acknowledge_registrations(&mut server, &[(WORKSPACE, DEFAULT_PATTERNS)]).await;

            let outside = "file:///path/to/outside";
            let files = ["a.txt", "b.txt"].map(|file| format!("{outside}/{file}"));
            for file in &files {
                server.send_request(did_open(file, "text")).await;
            }
            acknowledge_registrations(&mut server, &[(outside, DEFAULT_PATTERNS)]).await;
            for file in &files {
                server.send_request(did_close(file)).await;
            }
            acknowledge_unregistration(&mut server, outside).await;

            server.shutdown(2).await;
        }

        #[tokio::test]
        async fn test_change_revalidates_the_open_files_of_its_worker() {
            let builder = FakeToolBuilder {
                build_client_message: vec![fake_client_message()],
                ..FakeToolBuilder::new(DiagnosticMode::Push)
            };
            let mut server = TestServer::new_initialized(
                |client| create_backend(client, builder),
                initialize_request_workspace_folders(InitializeRequestOptions {
                    workspace_folders: Some(vec![
                        workspace_folder(WORKSPACE),
                        workspace_folder(NESTED_WORKSPACE),
                    ]),
                    initialization_options: Some(json!([
                        { "workspaceUri": NESTED_WORKSPACE, "options": { "key": 1 } },
                    ])),
                    ..Default::default()
                }),
            )
            .await;
            for _ in 0..2 {
                assert_eq!(server.recv_notification().await.method(), "window/showMessage");
            }
            let files =
                [WORKSPACE, NESTED_WORKSPACE].map(|uri| format!("{uri}/diagnostics.config"));
            for file in &files {
                server.send_request(did_open(file, "text")).await;
                assert_eq!(server.recv_diagnostics(file).await.len(), 1);
            }

            // The tool is built once for all changes, with the options that it had.
            let changed = format!("{NESTED_WORKSPACE}/tool.config");
            let unknown = format!("{NESTED_WORKSPACE}/unknown.config");
            server.send_request(did_change_watched_files(&[&unknown, &changed, &changed])).await;
            let expected = Message::String(format!("{NESTED_WORKSPACE}: text with {{\"key\":1}}"));
            assert_eq!(server.recv_diagnostics(&files[1]).await, [expected]);
            assert_eq!(server.recv_notification().await.method(), "window/showMessage");

            server.send_request(did_change_watched_files(&[&unknown])).await;
            server.send_request(did_change_watched_files(&[])).await;
            assert_eq!(server.workers(2).await, [WORKSPACE, NESTED_WORKSPACE]);

            // Nothing else was sent before.
            let uris = files.iter().map(|file| Uri::from(file.as_str())).collect();
            server.shutdown_with_diagnostic_clear(3, uris).await;
        }

        /// A client can request diagnostics before it replies to a refresh request, so the server
        /// has to answer while more replies are outstanding than it handles messages at once.
        #[tokio::test]
        async fn test_outstanding_diagnostic_refreshes_do_not_wedge_the_server() {
            let mut server = TestServer::new_initialized(
                |client| create_backend(client, FakeToolBuilder::new(DiagnosticMode::Pull)),
                initialize_request(InitializeRequestOptions {
                    pull_mode: true,
                    ..Default::default()
                }),
            )
            .await;
            let file = format!("{WORKSPACE}/diagnostics.config");
            server.send_request(did_open(&file, "text")).await;

            for _ in 0..4 {
                let changed = format!("{WORKSPACE}/tool.config");
                server.send_request(did_change_watched_files(&[&changed])).await;
                let refresh_request = server.recv_notification().await;
                assert_eq!(refresh_request.method(), "workspace/diagnostic/refresh");
            }

            server.send_request(diagnostic(2, &file)).await;
            let response =
                tokio::time::timeout(std::time::Duration::from_secs(10), server.recv_response())
                    .await
                    .expect("the server answers while refresh replies are outstanding");
            assert_eq!(response.id(), &Id::Number(2));

            server.shutdown(3).await;
        }
    }

    // ── Files outside every workspace folder ──────────────────────────────────
    #[cfg(not(target_os = "windows"))] // the parent directory of a non-windows path has another URI there
    mod outside_workspace_folders {
        use super::*;

        const OUTSIDE: &str = "file:///path/to/outside";

        #[tokio::test]
        async fn test_worker_lives_while_a_file_of_its_directory_is_open() {
            for folders in [None, Some(vec![workspace_folder(WORKSPACE)])] {
                let expected = |outside: &[&str]| {
                    let folders: &[&str] = if folders.is_some() { &[WORKSPACE] } else { &[] };
                    [folders, outside].concat().iter().map(ToString::to_string).collect::<Vec<_>>()
                };
                let mut server = new_push_server(initialize_request_workspace_folders(
                    InitializeRequestOptions {
                        workspace_folders: folders.clone(),
                        ..Default::default()
                    },
                ))
                .await;
                assert_eq!(server.workers(2).await, expected(&[]));

                // Two files in one directory share a worker, one in a subdirectory has its own.
                let file_a = format!("{OUTSIDE}/a.txt");
                let file_b = format!("{OUTSIDE}/b.txt");
                let subdirectory = format!("{OUTSIDE}/sub");
                let file_c = format!("{subdirectory}/c.txt");
                for file in [&file_a, &file_b, &file_c] {
                    server.send_request(did_open(file, "text")).await;
                }
                assert_eq!(server.workers(3).await, expected(&[OUTSIDE, &subdirectory]));

                server.send_request(did_close(&file_a)).await;
                assert_eq!(server.workers(4).await, expected(&[OUTSIDE, &subdirectory]));

                server.send_request(did_close(&file_c)).await;
                assert_eq!(server.workers(5).await, expected(&[OUTSIDE]));

                server.send_request(did_close(&file_b)).await;
                assert_eq!(server.workers(6).await, expected(&[]));

                server.shutdown(7).await;
            }
        }

        #[tokio::test]
        async fn test_worker_shows_client_message() {
            let builder = FakeToolBuilder {
                build_client_message: vec![fake_client_message()],
                ..Default::default()
            };
            let mut server = TestServer::new_initialized(
                |client| create_backend(client, builder),
                initialize_request_workspace_folders(InitializeRequestOptions::default()),
            )
            .await;

            server.send_request(did_open(&format!("{OUTSIDE}/a.txt"), "a")).await;
            let show_message = server.recv_notification().await;
            assert_eq!(show_message.method(), "window/showMessage");
            let params = show_message.params().unwrap();
            assert_eq!(params["message"], "Fake misconfiguration message");

            server.shutdown(4).await;
        }

        #[tokio::test]
        async fn test_non_file_uri_follows_workspace_folder_changes() {
            const ROOT: &str = "file:///";

            let mut server = new_push_server(initialize_request_workspace_folders(
                InitializeRequestOptions::default(),
            ))
            .await;

            let file = "untitled:diagnostics.config";
            server.send_request(did_open(file, "text")).await;
            let expected = Message::String(format!("{ROOT}: text"));
            assert_eq!(server.recv_diagnostics(file).await, [expected]);
            assert_eq!(server.workers(2).await, [ROOT]);

            let folder = || vec![workspace_folder(WORKSPACE)];
            for (added, removed, root) in [(folder(), vec![], WORKSPACE), (vec![], folder(), ROOT)]
            {
                server.send_request(workspace_folders_changed(added, removed)).await;
                assert_eq!(server.recv_diagnostics(file).await, []);
                let expected = Message::String(format!("{root}: text"));
                assert_eq!(server.recv_diagnostics(file).await, [expected]);
                assert_eq!(server.workers(3).await, [root]);
            }

            server.send_request(did_close(file)).await;
            assert_eq!(server.recv_diagnostics(file).await, []);
            assert_eq!(server.workers(4).await, [] as [&str; 0]);

            server.shutdown(5).await;
        }

        #[tokio::test]
        async fn test_push_diagnostics_cleared_on_close() {
            let mut server =
                new_push_server(initialize_request(InitializeRequestOptions::default())).await;

            let file = format!("{OUTSIDE}/diagnostics.config");
            server.send_request(did_open(&file, "content")).await;
            let expected = Message::String(format!("{OUTSIDE}: content"));
            assert_eq!(server.recv_diagnostics(&file).await, [expected]);

            // Closing the file shuts down its worker and clears the pushed diagnostics.
            server.send_request(did_close(&file)).await;
            assert_eq!(server.recv_diagnostics(&file).await, []);

            server.shutdown(2).await;
        }

        #[tokio::test]
        async fn test_open_file_follows_workspace_folder_changes() {
            let mut server =
                new_push_server(initialize_request(InitializeRequestOptions::default())).await;

            let file = format!("{OUTSIDE}/sub/diagnostics.config");
            let subdirectory = format!("{OUTSIDE}/sub");
            server.send_request(did_open(&file, "text")).await;
            let expected = Message::String(format!("{subdirectory}: text"));
            assert_eq!(server.recv_diagnostics(&file).await, [expected]);

            for (added, removed, root) in [
                (vec![workspace_folder(OUTSIDE)], vec![], OUTSIDE),
                (vec![], vec![workspace_folder(OUTSIDE)], &subdirectory),
            ] {
                server.send_request(workspace_folders_changed(added, removed)).await;
                assert_eq!(server.recv_diagnostics(&file).await, []);
                let expected = Message::String(format!("{root}: text"));
                assert_eq!(server.recv_diagnostics(&file).await, [expected]);
                assert_eq!(server.workers(2).await, [WORKSPACE, root]);
            }

            server.shutdown_with_diagnostic_clear(4, vec![Uri::from(file.as_str())]).await;
        }
    }
}
