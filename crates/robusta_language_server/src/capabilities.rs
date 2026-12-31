use tower_lsp_server::gen_lsp_types::{
    ChangeNotifications, ClientCapabilities, Save, SaveOptions, ServerCapabilities,
    TextDocumentSync, TextDocumentSyncKind, TextDocumentSyncOptions,
    WorkspaceFoldersServerCapabilities, WorkspaceOptions,
};

#[derive(Debug, Default, PartialEq, Eq, Clone)]
pub enum DiagnosticMode {
    Pull,
    Push,
    #[default]
    None,
}

#[derive(Default)]
pub struct Capabilities {
    /// Whether the client supports the `workspace/applyEdit` request.
    pub workspace_apply_edit: bool,
    /// Whether the client supports the `workspace/configuration` request.
    pub workspace_configuration: bool,
    /// Whether the client supports registering file watchers.
    pub dynamic_watchers: bool,
    /// Whether the client supports edits that name the version of the document.
    pub versioned_edits: bool,
    /// The diagnostic mode the server should use, should be overridden by the tool implementation.
    /// Defaults to `None`.
    pub diagnostic_mode: DiagnosticMode,
    /// Whether the client supports pull diagnostics.
    pub pull_diagnostics: bool,
    /// Whether the client supports the `workspace/diagnostic/refresh` request.
    pub refresh_diagnostics: bool,
}

impl From<ClientCapabilities> for Capabilities {
    fn from(value: ClientCapabilities) -> Self {
        let workspace_apply_edit = value
            .workspace
            .as_ref()
            .is_some_and(|workspace| workspace.apply_edit.is_some_and(|apply_edit| apply_edit));

        let workspace_configuration = value
            .workspace
            .as_ref()
            .is_some_and(|workspace| workspace.configuration.is_some_and(|config| config));

        let dynamic_watchers = value.workspace.as_ref().is_some_and(|workspace| {
            workspace.did_change_watched_files.is_some_and(|watched_files| {
                watched_files.dynamic_registration.is_some_and(|dynamic| dynamic)
            })
        });

        let versioned_edits = value.workspace.as_ref().is_some_and(|workspace| {
            workspace.workspace_edit.as_ref().is_some_and(|edit| {
                edit.document_changes.is_some_and(|document_changes| document_changes)
            })
        });
        let pull_diagnostics = value
            .text_document
            .as_ref()
            .is_some_and(|text_document| text_document.diagnostic.is_some());

        let refresh_diagnostics = value.workspace.as_ref().is_some_and(|workspace| {
            workspace.diagnostics.as_ref().is_some_and(|diagnostics| {
                diagnostics.refresh_support.is_some_and(|refresh| refresh)
            })
        });

        Self {
            workspace_apply_edit,
            workspace_configuration,
            dynamic_watchers,
            versioned_edits,
            pull_diagnostics,
            refresh_diagnostics,
            diagnostic_mode: DiagnosticMode::None,
        }
    }
}

pub fn server_capabilities() -> ServerCapabilities {
    ServerCapabilities {
        text_document_sync: Some(TextDocumentSync::Options(TextDocumentSyncOptions {
            change: Some(TextDocumentSyncKind::Full),
            open_close: Some(true),
            save: Some(Save::SaveOptions(SaveOptions { include_text: Some(false) })),
            ..Default::default()
        })),
        workspace: Some(WorkspaceOptions {
            workspace_folders: Some(WorkspaceFoldersServerCapabilities {
                supported: Some(true),
                change_notifications: Some(ChangeNotifications::Bool(true)),
            }),
            ..Default::default()
        }),
        ..ServerCapabilities::default()
    }
}
