// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/lexer/punctuation.rs
use crate::{Lexer, TokenKind};

impl Lexer<'_> {
    pub(super) fn read_dot(&mut self) -> TokenKind {
        if self.src[self.pos..].starts_with(b"...") {
            self.pos += 3;
            return TokenKind::Ellipsis;
        }
        self.pos += 1;
        if self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.decimal_literal_after_decimal_point()
        } else {
            TokenKind::Dot
        }
    }
}
