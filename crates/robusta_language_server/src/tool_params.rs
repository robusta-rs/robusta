use serde::Deserialize;
use tower_lsp_server::gen_lsp_types::{
    CodeActionContext, OptionalVersionedTextDocumentIdentifier, Range, TextDocumentEdit,
    TextDocumentIdentifier, TextEdit, Uri, WorkspaceEdit,
};

use crate::TextDocument;

/// Code-action request data passed from the language-server backend to a tool.
pub struct CodeActionParams<'a> {
    pub document: TextDocument<'a>,
    pub range: Range,
    pub context: CodeActionContext,
    /// Whether the client supports edits that name the version of the document.
    pub versioned_edits: bool,
}

/// Command request data passed from the language-server backend to a tool.
pub struct ExecuteCommandParams<'a> {
    pub command: String,
    pub document: TextDocument<'a>,
    /// Whether the client supports edits that name the version of the document.
    pub versioned_edits: bool,
}

/// The argument of a command, which names the document that the command is for.
#[derive(Deserialize)]
pub struct CommandArgs {
    pub uri: Uri,
}

impl TryFrom<Vec<serde_json::Value>> for CommandArgs {
    type Error = &'static str;

    fn try_from(value: Vec<serde_json::Value>) -> Result<Self, Self::Error> {
        let [argument] = <[_; 1]>::try_from(value)
            .map_err(|_| "Expected exactly one argument for the command")?;
        serde_json::from_value(argument).map_err(|_| "Failed to parse the command's argument")
    }
}

impl TextDocument<'_> {
    /// An edit of the document, which names its version if the client supports that.
    pub fn workspace_edit(&self, edits: Vec<TextEdit>, versioned_edits: bool) -> WorkspaceEdit {
        let uri = self.uri.clone();
        if !versioned_edits {
            return WorkspaceEdit {
                #[expect(clippy::disallowed_types)]
                changes: Some(std::collections::HashMap::from([(uri, edits)])),
                ..WorkspaceEdit::default()
            };
        }
        let text_document = OptionalVersionedTextDocumentIdentifier::new(
            self.version,
            TextDocumentIdentifier { uri },
        );
        let edits = edits.into_iter().map(Into::into).collect();
        WorkspaceEdit {
            document_changes: Some(vec![TextDocumentEdit::new(text_document, edits).into()]),
            ..WorkspaceEdit::default()
        }
    }
}
