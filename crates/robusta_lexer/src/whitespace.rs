// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/lexer/whitespace.rs
use robusta_syntax::{
    identifier::{is_horizontal_whitespace, is_identifier_start_ascii},
    line_terminator::is_line_terminator,
};

use super::{Lexer, TokenKind, byte_handlers::single_byte_token};

impl Lexer<'_> {
    pub(super) fn whitespace_handler(&mut self) -> TokenKind {
        while self.peek().is_some_and(is_horizontal_whitespace) {
            self.pos += 1;
        }
        TokenKind::Skip
    }

    pub(super) fn line_break_handler(&mut self) {
        self.trivia_builder.handle_newline();
        self.pos = self.line_whitespace_end(self.pos);
    }

    /// Find the end of the indentation from `start`, and of any further line breaks.
    #[inline]
    fn line_whitespace_end(&self, start: usize) -> usize {
        let remaining = &self.src[start..];
        let len = remaining
            .iter()
            .position(|&byte| !is_horizontal_whitespace(byte) && !is_line_terminator(byte))
            .unwrap_or(remaining.len());
        start + len
    }

    /// Read the next token, where the first trivia seen since the previous token is the line break
    /// at `pos`.
    ///
    /// A line break is usually followed by indentation, then a keyword, an identifier or `}`.
    /// Those tokens are finished here. They need no record of the line break, which only matters
    /// to comments.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    pub(super) fn line_break_token(&mut self, pos: usize) {
        let start = self.line_whitespace_end(pos + 1);
        if let Some(&byte) = self.src.get(start) {
            if is_identifier_start_ascii(byte) {
                // Keywords are more common than identifiers at the start of a line,
                // so check for a keyword whatever the first letter is.
                return self.identifier_token::<true>(start);
            }
            if let Some(kind) = single_byte_token(byte) {
                self.pos = start + 1;
                return self.finish_fresh_token(kind, start);
            }
        }
        self.next_token_after_line_break(start);
    }

    /// Not inlined into `line_break_token`, so the tokens which that finishes do not pay
    /// for the stack frame which this requires.
    #[inline(never)]
    fn next_token_after_line_break(&mut self, start: usize) {
        self.trivia_builder.handle_newline();
        self.pos = start;
        self.next_token_after_trivia();
    }
}
