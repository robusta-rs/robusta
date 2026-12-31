use serde::Deserialize;
use tower_lsp_server::gen_lsp_types::Uri;

/// The options that the client sets for one workspace folder.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceOption {
    pub workspace_uri: Uri,
    pub options: serde_json::Value,
}
