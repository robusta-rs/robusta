/// Represents language IDs passed from the client in `textDocument/didOpen` notifications.
///
/// For a file, the extension selects the language, as on the command line.
/// For a document that is not a file (e.g. `untitled:`), the language ID does.
///
/// For a starting list of known language identifiers, see:
/// <https://code.visualstudio.com/docs/languages/identifiers#_known-language-identifiers>
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LanguageId(String);

impl LanguageId {
    pub fn new(id: String) -> Self {
        Self(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
