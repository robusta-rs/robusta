use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::Value;
use tokio::sync::{RwLock, RwLockReadGuard};
use tower_lsp_server::{
    gen_lsp_types::{Unregistration, Uri, WorkspaceFolder},
    jsonrpc::{Error, Result},
};
use tracing::debug;

use crate::{
    ClientMessage,
    capabilities::DiagnosticMode,
    file_system::ResolvedPath,
    tool::ToolBuilder,
    uri_utils::{file_path_to_uri, is_file_uri, uri_to_file_path},
    worker::{WorkerScope, WorkspaceWorker},
};

/// The root URI of the worker for documents that are not files, while no workspace folder is open.
const FILE_SYSTEM_ROOT: &str = "file:///";

/// A RAII guard that holds a shared read lock over the workers list and exposes
/// a reference to a single [`WorkspaceWorker`] inside it.
///
/// Obtained from [`WorkerManager::get_worker_for_uri`].
/// The read lock is held for as long as this guard is alive.
pub struct WorkerGuard<'a> {
    workers: RwLockReadGuard<'a, Vec<WorkspaceWorker>>,
    index: usize,
}

impl std::ops::Deref for WorkerGuard<'_> {
    type Target = WorkspaceWorker;

    fn deref(&self) -> &Self::Target {
        &self.workers[self.index]
    }
}

/// Manages the lifecycle of `WorkspaceWorker`s for the language server.
///
/// Responsibilities:
/// - Storing and providing access to all active workers (one per root directory).
/// - Creating workers via the stored [`ToolBuilder`] so callers do not need
///   direct access to it.
/// - Finding the most-specific worker for any given file URI.
/// - Dynamically creating / tearing down workers for open files outside every
///   workspace folder.
/// - Handling workspace-folder additions and removals atomically.
///
/// **Workers are never cloned** – they are expensive and each root URI must
/// have at most one live worker at any point in time.
pub struct WorkerManager {
    workers: RwLock<Vec<WorkspaceWorker>>,
    tool_builder: Arc<dyn ToolBuilder>,
}

impl WorkerManager {
    /// Create a new [`WorkerManager`] with no workers.
    pub fn new(tool_builder: Arc<dyn ToolBuilder>) -> Self {
        Self { workers: RwLock::new(vec![]), tool_builder }
    }

    // ── Stopping ──────────────────────────────────────────────────────────────

    /// Shut down all workers and clear the worker list.
    /// Returns the URIs for which diagnostics should be cleared.
    pub async fn stop_manager(&self) -> Vec<Uri> {
        let workers = std::mem::take(&mut *self.workers.write().await);
        // The client drops the file watchers itself.
        Self::shutdown_workers(workers).await.0
    }

    /// Shut down `workers`, which are no longer in the list.
    /// Returns the URIs for which diagnostics should be cleared, and the file watchers that
    /// should be unregistered.
    pub async fn shutdown_workers(
        workers: Vec<WorkspaceWorker>,
    ) -> (Vec<Uri>, Vec<Unregistration>) {
        let mut clear_uris = vec![];
        let mut unregistrations = vec![];
        for worker in workers {
            let (uris, unregistration) = worker.shutdown().await;
            clear_uris.extend(uris);
            unregistrations.extend(unregistration);
        }
        (clear_uris, unregistrations)
    }

    // ── State accessors ───────────────────────────────────────────────────────

    /// Acquire a shared read lock over the worker list.
    pub async fn read_workers(&self) -> RwLockReadGuard<'_, Vec<WorkspaceWorker>> {
        self.workers.read().await
    }

    /// Access the tool builder.
    pub fn read_tool_builder(&self) -> &Arc<dyn ToolBuilder> {
        &self.tool_builder
    }

    // ── Worker creation ───────────────────────────────────────────────────────

    /// Append new workers to the list.
    pub async fn add_workers(&self, workers: Vec<WorkspaceWorker>) {
        self.workers.write().await.extend(workers);
    }

    /// Build a new `WorkspaceWorker` for the given workspace folder without
    /// starting it.  Call `WorkspaceWorker::start_worker` afterwards.
    pub fn create_worker(&self, root_uri: Uri, diagnostic_mode: DiagnosticMode) -> WorkspaceWorker {
        WorkspaceWorker::new(
            root_uri,
            WorkerScope::WorkspaceFolder,
            Arc::clone(&self.tool_builder),
            diagnostic_mode,
        )
    }

    // ── Lookup helpers (associated functions) ─────────────────────────────────

    /// Return the index of the most specific workspace worker for a given URI,
    /// or `None` when no worker covers `uri`.
    ///
    /// For non-`file://` URIs, this is the worker of the first workspace folder,
    /// or of the file system's root while no folder is open.
    fn find_worker_index_for_uri(workers: &[WorkspaceWorker], uri: &Uri) -> Option<usize> {
        if !is_file_uri(uri) {
            return workers
                .iter()
                .position(|worker| worker.scope() == WorkerScope::WorkspaceFolder)
                .or_else(|| workers.iter().position(Self::is_for_file_system_root));
        }

        // The directory is resolved instead of the file, which may not be saved yet.
        let directory = ResolvedPath::from(Self::get_parent_dir(uri)?);

        workers
            .iter()
            .enumerate()
            .filter_map(|(i, worker)| {
                let root = ResolvedPath::try_from(worker.get_root_uri()).ok()?;
                let covers = match worker.scope() {
                    WorkerScope::Directory => directory.as_path() == root.as_path(),
                    WorkerScope::WorkspaceFolder => directory.as_path().starts_with(root.as_path()),
                };
                covers.then(|| (i, (worker.scope(), root.as_path().as_os_str().len())))
            })
            .max_by_key(|(_, specificity)| *specificity)
            .map(|(i, _)| i)
    }

    /// Find the most specific workspace worker for a given URI.
    ///
    /// When multiple workers are responsible for a URI (e.g., in nested
    /// workspaces), this returns the worker with the longest matching path.
    ///
    /// For non-`file://` URIs, the worker of the first workspace folder is returned.
    pub async fn get_worker_for_uri(&self, uri: &Uri) -> Option<WorkerGuard<'_>> {
        let workers = self.workers.read().await;
        let index = Self::find_worker_index_for_uri(&workers, uri)?;
        Some(WorkerGuard { workers, index })
    }

    fn is_for_file_system_root(worker: &WorkspaceWorker) -> bool {
        worker.get_root_uri().0 == FILE_SYSTEM_ROOT
    }

    /// Return the parent directory of a `file://` URI, or `None`
    /// when the URI has no parent or cannot be converted to a path.
    fn get_parent_dir(file_uri: &Uri) -> Option<PathBuf> {
        uri_to_file_path(file_uri)?.parent().map(Path::to_path_buf)
    }

    /// Validate that every URI in `workspaces` can be resolved to a local file
    /// path.  Returns an LSP error on the first invalid URI.
    ///
    /// # Errors
    /// * If any URI in `workspaces` cannot be converted to a file path, an error is returned indicating which URI was invalid.
    pub fn assert_workspaces_are_valid_paths(workspaces: &[Uri]) -> Result<()> {
        for uri in workspaces {
            if uri_to_file_path(uri).is_none() {
                return Err(Error::invalid_params(format!(
                    "workspace URI is not a valid file path: {uri}",
                )));
            }
        }
        Ok(())
    }

    // ── Workspace-folder change handling ──────────────────────────────────────

    /// Remove the workers that workspace folder additions/removals leave
    /// without files: those of the **removed** folders, and those of the
    /// directories inside an **added** folder. An added folder also takes over
    /// the documents that are not files.
    ///
    /// Returns the workers that the caller must shut down (after releasing any
    /// locks held).
    pub async fn update_workspace_folders(
        &self,
        added: &[WorkspaceFolder],
        removed: &[WorkspaceFolder],
    ) -> Vec<WorkspaceWorker> {
        let added = added
            .iter()
            .filter_map(|folder| ResolvedPath::try_from(&folder.uri).ok())
            .collect::<Vec<_>>();
        self.workers
            .write()
            .await
            .extract_if(.., |worker| match worker.scope() {
                WorkerScope::WorkspaceFolder => {
                    removed.iter().any(|folder| &folder.uri == worker.get_root_uri())
                }
                WorkerScope::Directory if Self::is_for_file_system_root(worker) => {
                    !added.is_empty()
                }
                WorkerScope::Directory => {
                    ResolvedPath::try_from(worker.get_root_uri()).is_ok_and(|directory| {
                        added.iter().any(|root| directory.as_path().starts_with(root.as_path()))
                    })
                }
            })
            .collect()
    }

    // ── Files outside every workspace folder ──────────────────────────────────

    /// Ensure a `WorkspaceWorker` is responsible for the given URI: outside every
    /// workspace folder, one for its parent directory, or for the file system's
    /// root when it is not a `file://` URI.
    ///
    /// Returns the messages of a new worker, to be sent to the client.
    pub async fn ensure_worker_for_uri(
        &self,
        uri: &Uri,
        diagnostic_mode: DiagnosticMode,
    ) -> Vec<ClientMessage> {
        // Fast path: avoid a write lock when a suitable worker already exists.
        if self.get_worker_for_uri(uri).await.is_some() {
            return vec![];
        }
        let root_uri = if is_file_uri(uri) {
            Self::get_parent_dir(uri).and_then(file_path_to_uri)
        } else {
            Some(Uri::from(FILE_SYSTEM_ROOT))
        };
        let Some(root_uri) = root_uri else {
            return vec![];
        };

        debug!("creating worker for {root_uri}, outside every workspace folder");
        let worker = WorkspaceWorker::new(
            root_uri,
            WorkerScope::Directory,
            Arc::clone(&self.tool_builder),
            diagnostic_mode,
        );
        // The client sets options only for its workspace folders.
        let client_messages = worker.start_worker(Value::Null).await;

        // Re-check the worker list because a concurrent call (e.g., another
        // `didOpen` or `didChangeWorkspaceFolders`) may have beaten us here.
        let mut workers = self.workers.write().await;
        if Self::find_worker_index_for_uri(&workers, uri).is_some() {
            return vec![];
        }
        workers.push(worker);
        client_messages
    }

    /// Shut down and remove the worker for the directory of `closed_uri` when
    /// it lies outside every workspace folder and none of its files is open.
    ///
    /// Returns what [`shutdown_workers`](Self::shutdown_workers) does.
    pub async fn try_shutdown_empty_directory(
        &self,
        closed_uri: &Uri,
        open_uris: &[Uri],
    ) -> (Vec<Uri>, Vec<Unregistration>) {
        let worker = {
            let mut workers = self.workers.write().await;
            let Some(index) = Self::find_worker_index_for_uri(&workers, closed_uri) else {
                return Default::default();
            };
            if workers[index].scope() != WorkerScope::Directory
                || open_uris
                    .iter()
                    .any(|uri| Self::find_worker_index_for_uri(&workers, uri) == Some(index))
            {
                return Default::default();
            }
            debug!("shutting down empty worker for {}", workers[index].get_root_uri());
            // Keep the order, which decides the first workspace folder.
            workers.remove(index)
        }; // write lock released here

        Self::shutdown_workers(vec![worker]).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tower_lsp_server::gen_lsp_types::Uri;

    use crate::{DiagnosticMode, tests::FakeToolBuilder, worker_manager::WorkerManager};

    async fn create_manager(root_uris: &[&str]) -> WorkerManager {
        let manager = WorkerManager::new(Arc::new(FakeToolBuilder::default()));
        let workers = root_uris
            .iter()
            .map(|uri| manager.create_worker(Uri::from(*uri), DiagnosticMode::None))
            .collect();
        manager.add_workers(workers).await;
        manager
    }

    async fn assert_worker(manager: &WorkerManager, uri: &str, root_uri: Option<&str>) {
        let worker = manager.get_worker_for_uri(&Uri::from(uri)).await;
        assert_eq!(worker.map(|worker| worker.get_root_uri().to_string()).as_deref(), root_uri);
    }

    #[tokio::test]
    async fn test_get_worker_for_uri_nested_workspaces() {
        let workspace = "file:///path/to/workspace";
        let deeper = "file:///path/to/workspace/deeper";
        let manager = create_manager(&[workspace, deeper]).await;

        assert_worker(&manager, "file:///path/to/workspace/deeper/File.java", Some(deeper)).await;
        assert_worker(&manager, "file:///path/to/workspace/File.java", Some(workspace)).await;
        assert_worker(&manager, "file:///path/to/other/File.java", None).await;
    }

    #[tokio::test]
    async fn test_get_worker_for_uri_similar_names() {
        let workspace = "file:///path/to/workspace";
        let workspace2 = "file:///path/to/workspace-2";
        let manager = create_manager(&[workspace, workspace2]).await;

        assert_worker(&manager, "file:///path/to/workspace-2/File.java", Some(workspace2)).await;
        assert_worker(&manager, "file:///path/to/workspace/File.java", Some(workspace)).await;
    }

    #[tokio::test]
    async fn test_get_worker_for_uri_no_workers() {
        let manager = create_manager(&[]).await;

        assert_worker(&manager, "file:///path/to/workspace/File.java", None).await;
    }

    #[tokio::test]
    async fn test_get_worker_for_uri_untitled_with_nested_workspaces() {
        let workspace = "file:///path/to/workspace";
        let deeper = "file:///path/to/workspace/deeper";
        let manager = create_manager(&[workspace, deeper]).await;

        for uri in [
            "untitled:Untitled-1",
            "untitled:///path/to/workspace/deeper/File.java",
            "vscode-userdata:///Untitled-1",
        ] {
            assert_worker(&manager, uri, Some(workspace)).await;
        }
    }

    #[tokio::test]
    async fn test_get_worker_for_uri_untitled_no_workspace() {
        let manager = create_manager(&[]).await;
        assert_worker(&manager, "untitled:Untitled-1", None).await;

        for uri in ["file:///path/to/directory/File.java", "untitled:Untitled-1"] {
            manager.ensure_worker_for_uri(&Uri::from(uri), DiagnosticMode::None).await;
        }
        assert_worker(&manager, "untitled:Untitled-1", Some("file:///")).await;

        // A workspace folder comes before the workers that are there already.
        let workspace = "file:///path/to/workspace";
        let worker = manager.create_worker(Uri::from(workspace), DiagnosticMode::None);
        manager.add_workers(vec![worker]).await;
        assert_worker(&manager, "untitled:Untitled-1", Some(workspace)).await;
    }

    #[tokio::test]
    async fn test_get_worker_for_uri_untitled_after_empty_directory() {
        let manager = create_manager(&[]).await;
        let file = Uri::from("file:///path/to/directory/File.java");
        manager.ensure_worker_for_uri(&file, DiagnosticMode::None).await;
        let folders = ["file:///path/to/workspace", "file:///path/to/workspace-2"];
        let workers =
            folders.map(|uri| manager.create_worker(Uri::from(uri), DiagnosticMode::None));
        manager.add_workers(workers.into()).await;

        manager.try_shutdown_empty_directory(&file, &[]).await;
        assert_worker(&manager, "untitled:Untitled-1", Some(folders[0])).await;
    }

    /// A file that was never saved has the worker of its existing directory, whose
    /// path can lead through a symlink.
    #[tokio::test]
    async fn test_get_worker_for_uri_unsaved_file() {
        use crate::uri_utils::file_path_to_uri;

        let directory = tempfile::tempdir().unwrap();
        let root_uri = file_path_to_uri(directory.path()).unwrap().to_string();
        let manager = create_manager(&[&root_uri]).await;

        assert_worker(&manager, &format!("{root_uri}/Unsaved.java"), Some(&root_uri)).await;
    }

    #[tokio::test]
    #[cfg(target_os = "windows")]
    async fn test_get_workspace_folder_case_insensitivity() {
        use crate::uri_utils::file_path_to_uri;
        use cow_utils::CowUtils;

        let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("same_path_different_uri");
        let root_path = fixture.to_string_lossy();
        let root_path = root_path.cow_replace("same_path_different_uri", "Same_Path_different_uri");
        let root_uri = file_path_to_uri(root_path.as_ref()).unwrap().to_string();
        let manager = create_manager(&[&root_uri]).await;

        // File with different case should still match on Windows
        let file = file_path_to_uri(fixture.join("test.txt")).unwrap().to_string();
        assert_worker(&manager, &file, Some(&root_uri)).await;
    }
}
