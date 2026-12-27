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
