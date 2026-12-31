// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/apps/oxfmt/src/lsp/server_formatter.rs

use std::sync::Arc;

use robusta_allocator::AllocatorPool;
use robusta_language_server::{TextDocument, Tool, offset_to_position, uri_utils::is_file_uri};
use tower_lsp_server::gen_lsp_types::{
    DocumentFormattingProvider, Range, ServerCapabilities, TextEdit,
};

use crate::{
    core::config::SelectionFeatures,
    lsp::server_tool::{ServerScope, read_text},
    service::format_text,
};

pub struct ServerFormatter {
    scope: Arc<ServerScope>,
    allocator_pool: AllocatorPool,
}

impl Tool for ServerFormatter {
    fn run_format(&self, document: TextDocument) -> Result<Vec<TextEdit>, String> {
        let features = SelectionFeatures::FORMAT;
        let file = if is_file_uri(document.uri) {
            self.scope.select(document.uri, features)?
        } else {
            self.scope.select_in_memory(document.uri, &document.language_id, features)?
        };
        let Some(file) = file else {
            return Ok(vec![]); // No formatting for this file (unsupported or ignored)
        };
        let Some(options) = file.format_options() else {
            return Ok(vec![]); // The file's configuration is invalid
        };

        let source_text = read_text(&document, &file.path)?;
        match format_text(&source_text, options, &self.allocator_pool) {
            Ok(code) => {
                if code == *source_text {
                    return Ok(vec![]);
                }

                Ok(vec![minimal_text_edit(&source_text, &code)])
            }
            // Errors should not be returned to the user.
            // The user probably wanted to format while typing incomplete code.
            Err(_) => Ok(vec![]),
        }
    }
}

impl ServerFormatter {
    pub fn new(scope: Arc<ServerScope>) -> Self {
        Self { scope, allocator_pool: AllocatorPool::new(1) }
    }

    pub fn server_capabilities(capabilities: &mut ServerCapabilities) {
        capabilities.document_formatting_provider = Some(DocumentFormattingProvider::Bool(true));
    }
}

/// The minimal text edit that transforms `source_text` into `code`, which must differ from it.
pub fn minimal_text_edit(source_text: &str, code: &str) -> TextEdit {
    let (start, end, replacement) = compute_minimal_text_edit(source_text, code);
    let start_position = offset_to_position(source_text, start);
    let end_position = offset_to_position(source_text, end);
    TextEdit::new(Range::new(start_position, end_position), replacement.to_string())
}

/// Returns the minimal text edit (start, end, replacement) to transform `source_text` into `formatted_text`
///
/// Respects EOL characters as a whole edit. Appending `\r` before `\n` is invalid and should be treated as a single edit replacing `\n` with `\r\n`.
#[expect(clippy::cast_possible_truncation)]
fn compute_minimal_text_edit<'a>(
    source_text: &str,
    formatted_text: &'a str,
) -> (u32, u32, &'a str) {
    debug_assert_ne!(
        source_text, formatted_text,
        "compute_minimal_text_edit: source_text and formatted_text must be different"
    );

    // Find common prefix (byte offset)
    let mut prefix_byte = 0;
    for (a, b) in source_text.chars().zip(formatted_text.chars()) {
        if a == b {
            prefix_byte += a.len_utf8();
        } else {
            break;
        }
    }

    // Find common suffix (byte offset from end)
    let mut suffix_byte = 0;
    let src_bytes = source_text.as_bytes();
    let fmt_bytes = formatted_text.as_bytes();
    let src_len = src_bytes.len();
    let fmt_len = fmt_bytes.len();

    while suffix_byte < src_len - prefix_byte && suffix_byte < fmt_len - prefix_byte {
        let src_idx = src_len - 1 - suffix_byte;
        let fmt_idx = fmt_len - 1 - suffix_byte;

        // Prevents appending `\r` to a line ending in `\n`, instead we want to replace `\n` with `\r\n` in this case,
        // aligning how LSP text documents are represented (line / column editing, instead of bytes).
        if src_bytes[src_idx] == b'\n' && fmt_bytes[fmt_idx] == b'\n' {
            let src_has_cr = src_idx > 0 && src_bytes[src_idx - 1] == b'\r';
            let fmt_has_cr = fmt_idx > 0 && fmt_bytes[fmt_idx - 1] == b'\r';

            if src_has_cr != fmt_has_cr {
                break;
            }
        }

        if src_bytes[src_idx] != fmt_bytes[fmt_idx] {
            break;
        }

        suffix_byte += 1;
    }

    // The suffix is compared byte by byte, so it can stop inside a multi-byte char
    // whose trailing bytes match the char on the other side (e.g. `é` C3 A9 vs `©` C2 A9).
    // Shrink it until both cut points are char boundaries.
    while !source_text.is_char_boundary(src_len - suffix_byte)
        || !formatted_text.is_char_boundary(fmt_len - suffix_byte)
    {
        suffix_byte -= 1;
    }

    let start = prefix_byte as u32;
    let end = (src_len - suffix_byte) as u32;
    let replacement_start = prefix_byte;
    let replacement_end = fmt_len - suffix_byte;
    let replacement = &formatted_text[replacement_start..replacement_end];

    (start, end, replacement)
}

#[cfg(test)]
mod tests_builder {
    use robusta_language_server::{Capabilities, ToolBuilder};
    use tower_lsp_server::gen_lsp_types::{DocumentFormattingProvider, ServerCapabilities};

    use crate::lsp::server_tool::ServerToolBuilder;

    #[test]
    fn test_server_capabilities() {
        let mut capabilities = ServerCapabilities::default();
        ServerToolBuilder.server_capabilities(&mut capabilities, &mut Capabilities::default());

        assert_eq!(
            capabilities.document_formatting_provider,
            Some(DocumentFormattingProvider::Bool(true))
        );
    }
}

#[cfg(test)]
mod tests {
    use robusta_language_server::{LanguageId, TextDocument, Tool, offset_to_position};

    use super::compute_minimal_text_edit;
    use crate::lsp::tester::Tester;

    #[test]
    fn test_format() {
        Tester::new("fixtures/lsp/format").test_and_snapshot_format(&[
            "Unformatted.java",
            "NonBmp.java",
            "Formatted.java",
            "SyntaxError.java",
        ]);
    }

    #[test]
    fn test_ignored_file() {
        for (root, ignored, formatted) in [
            ("ignore_patterns", "Ignored.java", "nested/NotIgnored.java"),
            ("tool_ignore_patterns", "NotFormatted.java", "NotLinted.java"),
            ("gitignore", "build/Ignored.java", "src/NotIgnored.java"),
            ("format", "Example.txt", "Example.java"),
        ] {
            let root = format!("fixtures/lsp/{root}");
            let tester = Tester::new(&root);
            let tool = tester.create_tool();
            for (file, expected) in [(ignored, 0), (formatted, 1)] {
                let uri = tester.get_file_uri(file);
                let document = TextDocument::new(
                    &uri,
                    LanguageId::default(),
                    Some("class   Example {}\n".into()),
                );
                assert_eq!(tool.run_format(document).unwrap().len(), expected, "{root}/{file}");
            }
        }
    }

    /// `robusta lint` does not read `.editorconfig`, so its error stops formatting alone.
    #[test]
    fn test_invalid_editorconfig() {
        let tester = Tester::new("fixtures/lsp/invalid_editorconfig");
        let tool = tester.create_tool();
        let uri = tester.get_file_uri("Example.java");

        let diagnostics = tool.run_diagnostic(TextDocument::new(&uri, LanguageId::default(), None));
        assert_eq!(diagnostics.unwrap().unwrap().len(), 1);

        let error =
            tool.run_format(TextDocument::new(&uri, LanguageId::default(), None)).unwrap_err();
        assert!(error.contains(".editorconfig"), "{error}");
        assert_eq!(
            tool.run_format(TextDocument::new(&uri, LanguageId::default(), None)),
            Ok(vec![])
        );
    }

    #[test]
    fn test_invalid_baseline() {
        let tester = Tester::new("fixtures/lsp/invalid_baseline");
        let (tool, _) = tester.build_tool();
        let uri = tester.get_file_uri("Example.java");
        let document =
            TextDocument::new(&uri, LanguageId::default(), Some("class   Example {}\n".into()));
        assert_eq!(tool.run_format(document).unwrap().len(), 1);
    }

    #[test]
    fn test_invalid_config() {
        let text = "class   Example {}\n";
        for (root, files) in [
            ("invalid_config", [("Example.java", 0), ("valid/Example.java", 1)]),
            ("invalid_nested_config", [("nested/Example.java", 0), ("Example.java", 1)]),
        ] {
            let root = format!("fixtures/lsp/{root}");
            let tester = Tester::new(&root);
            let (tool, _) = tester.build_tool();
            for (file, expected) in files {
                let uri = tester.get_file_uri(file);
                let document = TextDocument::new(&uri, LanguageId::default(), Some(text.into()));
                assert_eq!(tool.run_format(document).unwrap().len(), expected, "{root}/{file}");
            }
        }
    }

    #[test]
    #[should_panic(
        expected = "compute_minimal_text_edit: source_text and formatted_text must be different"
    )]
    fn test_no_change() {
        let src = "abc";
        let formatted = "abc";
        compute_minimal_text_edit(src, formatted);
    }

    #[test]
    fn test_single_char_change() {
        let src = "abc";
        let formatted = "axc";
        let (start, end, replacement) = compute_minimal_text_edit(src, formatted);
        // Only 'b' replaced by 'x'
        assert_eq!((start, end, replacement), (1, 2, "x"));
    }

    #[test]
    fn test_insert_char() {
        let src = "abc";
        let formatted = "abxc";
        let (start, end, replacement) = compute_minimal_text_edit(src, formatted);
        // Insert 'x' after 'b'
        assert_eq!((start, end, replacement), (2, 2, "x"));
    }

    #[test]
    fn test_delete_char() {
        let src = "abc";
        let formatted = "ac";
        let (start, end, replacement) = compute_minimal_text_edit(src, formatted);
        // Delete 'b'
        assert_eq!((start, end, replacement), (1, 2, ""));
    }

    #[test]
    fn test_replace_multiple_chars() {
        let src = "abcdef";
        let formatted = "abXYef";
        let (start, end, replacement) = compute_minimal_text_edit(src, formatted);
        // Replace "cd" with "XY"
        assert_eq!((start, end, replacement), (2, 4, "XY"));
    }

    #[test]
    fn test_replace_multiple_chars_between_similars_complex() {
        let src = "aYabYb";
        let formatted = "aXabXb";
        let (start, end, replacement) = compute_minimal_text_edit(src, formatted);
        assert_eq!((start, end, replacement), (1, 5, "XabX"));
    }

    #[test]
    fn test_unicode() {
        let src = "a😀b";
        let formatted = "a😃b";
        let (start, end, replacement) = compute_minimal_text_edit(src, formatted);
        // Replace 😀 with 😃
        assert_eq!((start, end, replacement), (1, 5, "😃"));
    }

    #[test]
    fn test_unicode_shared_trailing_bytes() {
        // 😀 (F0 9F 98 80) and 🙀 (F0 9F 99 80) share their last byte
        let src = "a😀b";
        let formatted = "a🙀b";
        let (start, end, replacement) = compute_minimal_text_edit(src, formatted);
        assert_eq!((start, end, replacement), (1, 5, "🙀"));

        // é (C3 A9) and © (C2 A9) share their last byte
        let (start, end, replacement) = compute_minimal_text_edit("é", "©");
        assert_eq!((start, end, replacement), (0, 2, "©"));
    }

    #[test]
    fn test_lsp_edit_range_ignores_unicode_line_separators() {
        let src = "a\u{2028}b\u{2029}c \nnext";
        let formatted = "a\u{2028}b\u{2029}c\nnext";
        let (start, end, replacement) = compute_minimal_text_edit(src, formatted);

        let start_position = offset_to_position(src, start);
        let end_position = offset_to_position(src, end);

        assert_eq!((start_position.line, start_position.character), (0, 5));
        assert_eq!((end_position.line, end_position.character), (0, 6));
        assert_eq!(replacement, "");
    }

    #[test]
    fn test_append() {
        let src = "a".repeat(100);
        let mut formatted = src.clone();
        formatted.push('b'); // Add a character at the end

        let (start, end, replacement) = compute_minimal_text_edit(&src, &formatted);
        assert_eq!((start, end, replacement), (100, 100, "b"));
    }

    #[test]
    fn test_prepend() {
        let src = "a".repeat(100);
        let mut formatted = String::from("b");
        formatted.push_str(&src); // Add a character at the start

        let (start, end, replacement) = compute_minimal_text_edit(&src, &formatted);
        assert_eq!((start, end, replacement), (0, 0, "b"));
    }

    #[test]
    #[expect(clippy::cast_possible_truncation)]
    fn test_replacing_line_breaks() {
        let src_lf = "line1\nline2\nline3";
        let src_crlf = "line1\r\nline2\r\nline3";

        // from LF to CRLF
        {
            let (start, end, replacement) = compute_minimal_text_edit(src_lf, src_crlf);
            assert_eq!((start, end, replacement), (5, src_lf.len() as u32 - 5, "\r\nline2\r\n"));
        }

        // from CRLF to LF
        {
            let (start, end, replacement) = compute_minimal_text_edit(src_crlf, src_lf);
            assert_eq!((start, end, replacement), (5, src_crlf.len() as u32 - 5, "\nline2\n"));
        }
    }
}
