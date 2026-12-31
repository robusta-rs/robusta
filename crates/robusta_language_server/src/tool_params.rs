use tower_lsp_server::gen_lsp_types::{
    CodeActionContext, OptionalVersionedTextDocumentIdentifier, Range, TextDocumentEdit,
    TextDocumentIdentifier, TextEdit, WorkspaceEdit,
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

impl CodeActionParams<'_> {
    /// An edit of the document, which names its version if the client supports that.
    pub fn workspace_edit(&self, edits: Vec<TextEdit>) -> WorkspaceEdit {
        let uri = self.document.uri.clone();
        if !self.versioned_edits {
            return WorkspaceEdit {
                #[expect(clippy::disallowed_types)]
                changes: Some(std::collections::HashMap::from([(uri, edits)])),
                ..WorkspaceEdit::default()
            };
        }
        let text_document = OptionalVersionedTextDocumentIdentifier::new(
            self.document.version,
            TextDocumentIdentifier { uri },
        );
        let edits = edits.into_iter().map(Into::into).collect();
        WorkspaceEdit {
            document_changes: Some(vec![TextDocumentEdit::new(text_document, edits).into()]),
            ..WorkspaceEdit::default()
        }
    }
}
