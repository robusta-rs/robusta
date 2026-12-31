use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use robusta_config::CONFIG_FILE_NAME;
use robusta_language_server::{
    Capabilities, ClientMessage, CodeActionParams, DiagnosticResult, ExecuteCommandParams,
    LanguageId, ResolvedPath, TextDocument, Tool, ToolBuildResult, ToolBuilder, WorkerScope,
    uri_utils::uri_to_file_path, utils::path_to_watch_pattern,
};
use robusta_linter::RunOptions;
use serde_json::Value;
use tower_lsp_server::{
    gen_lsp_types::{
        CodeActionResponse, MessageType, Pattern, ServerCapabilities, TextEdit, Uri, WorkspaceEdit,
    },
    jsonrpc::Error,
};

use crate::{
    baseline::{self, Baseline, Mode},
    core::config::{SelectionFeatures, editorconfig},
    lsp::{
        create_fake_file_path, options::ServerOptions, server_formatter::ServerFormatter,
        server_linter::ServerLinter,
    },
    utils::normalize_path,
    walk::{SelectedFile, SelectionScope},
};

/// The files besides `robusta.yaml` that apply to every directory below their own.
const INHERITED_FILES: [&str; 3] = [editorconfig::FILE_NAME, ".gitignore", ".git/info/exclude"];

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
            worker_scope: scope,
            selection: Mutex::new(selection),
        });
        let formatter = options.format_enable.then(|| ServerFormatter::new(Arc::clone(&scope)));
        let linter = options.lint_enable.then(|| {
            let baseline = Baseline::load(root_path, Mode::Enforce);
            errors.extend(baseline.as_ref().err().cloned());
            ServerLinter::new(Arc::clone(&scope), baseline, Arc::clone(&options))
        });
        let client_messages = errors
            .into_iter()
            .map(|message| ClientMessage { message, r#type: MessageType::Error })
            .collect();
        (ServerTool { options, scope, formatter, linter }, client_messages)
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
    scope: Arc<ServerScope>,
    formatter: Option<ServerFormatter>,
    linter: Option<ServerLinter>,
}

impl Tool for ServerTool {
    fn needs_restart(&self, options: &Value) -> bool {
        *self.options != ServerOptions::from(options)
    }

    fn get_watcher_patterns(&self) -> Vec<Pattern> {
        let is_recursive = self.scope.worker_scope == WorkerScope::WorkspaceFolder;
        let pattern = |file: &str, is_recursive: bool| {
            if is_recursive { format!("**/{file}") } else { file.to_string() }
        };
        let config = match self.config_path() {
            Some(path) => {
                path_to_watch_pattern(path.strip_prefix(&self.scope.root_path).unwrap_or(&path))
            }
            // Watch subdirectories too only when nested config discovery is on.
            None => pattern(CONFIG_FILE_NAME, is_recursive && !self.options.disable_nested_config),
        };
        let mut patterns = vec![config, baseline::FILE_NAME.to_string()];
        patterns.extend(INHERITED_FILES.map(|file| pattern(file, is_recursive)));
        patterns
    }

    fn is_affected_by(&self, changed_uri: &Uri) -> bool {
        let is_config = self.config_path().is_some_and(|path| {
            ResolvedPath::try_from(changed_uri)
                .is_ok_and(|changed| changed.as_path() == ResolvedPath::from(path).as_path())
        });
        is_config || self.scope.reads(changed_uri)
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

impl ServerTool {
    /// The configuration file that the client chose.
    fn config_path(&self) -> Option<PathBuf> {
        let config_path = self.options.config_path.as_ref()?;
        Some(normalize_path(self.scope.root_path.join(config_path)))
    }
}

/// Selects files as a run in the root directory does.
pub struct ServerScope {
    root_path: PathBuf,
    worker_scope: WorkerScope,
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

    /// Select an in-memory document as a file in the root directory, or `None` if its language is
    /// not Java or the configuration excludes it.
    pub fn select_in_memory(
        &self,
        uri: &Uri,
        language_id: &LanguageId,
        features: SelectionFeatures,
    ) -> Result<Option<SelectedFile>, String> {
        if language_id.as_str() != "java" {
            return Ok(None);
        }
        let path = create_fake_file_path(&self.root_path, uri);
        self.selection.lock().expect("no selection panicked").select_virtual_file(path, features)
    }

    /// Whether a run reads the file of `uri`, or would if it existed, for the Java files that it
    /// selects.
    fn reads(&self, uri: &Uri) -> bool {
        let Some(path) = uri_to_file_path(uri).map(normalize_path) else { return false };
        let path_below_root = self.path_below_root(uri);
        if path_below_root == Some(self.root_path.join(baseline::FILE_NAME)) {
            return true;
        }
        let mut inherited_files = INHERITED_FILES.iter().chain([&CONFIG_FILE_NAME]);
        let Some(file) = inherited_files.find(|file| path.ends_with(file)) else { return false };
        if path_below_root.is_some() && self.worker_scope == WorkerScope::WorkspaceFolder {
            return true;
        }
        let root = ResolvedPath::from(self.root_path.clone());
        let directory = path.ancestors().nth(Path::new(file).components().count());
        directory.is_some_and(|directory| {
            root.as_path().starts_with(ResolvedPath::from(directory.to_path_buf()).as_path())
        })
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

#[cfg(test)]
mod test_watchers {
    use cow_utils::CowUtils;
    use robusta_language_server::{Tool, WorkerScope};
    use serde_json::{Value, json};

    use crate::lsp::{server_tool::ServerToolBuilder, tester::Tester};

    fn get_watcher_patterns(scope: WorkerScope, options: &Value) -> Vec<String> {
        let root_uri = Tester::new("fixtures/lsp/no_errors").get_root_uri();
        ServerToolBuilder::build(&root_uri, scope, options).0.get_watcher_patterns()
    }

    #[test]
    fn test_workspace_folder() {
        let absolute = std::env::temp_dir().join("robusta.yaml");
        let absolute = absolute.to_str().unwrap();
        for (options, config) in [
            (json!({}), "**/robusta.yaml"),
            (json!({ "disableNestedConfig": true }), "robusta.yaml"),
            (json!({ "configPath": "./config/../{custom}.yaml" }), r"\{custom\}.yaml"),
            (json!({ "configPath": absolute }), &absolute.cow_replace('\\', "/")),
        ] {
            assert_eq!(
                get_watcher_patterns(WorkerScope::WorkspaceFolder, &options),
                [
                    config,
                    "robusta-suppressions.json",
                    "**/.editorconfig",
                    "**/.gitignore",
                    "**/.git/info/exclude",
                ]
            );
        }
    }

    #[test]
    fn test_directory() {
        assert_eq!(
            get_watcher_patterns(WorkerScope::Directory, &Value::Null),
            [
                "robusta.yaml",
                "robusta-suppressions.json",
                ".editorconfig",
                ".gitignore",
                ".git/info/exclude",
            ]
        );
    }
}
