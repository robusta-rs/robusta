// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_parser/src/cursor.rs

//! Token cursor

use super::*;

impl Parser<'_> {
    pub(crate) fn cur(&self) -> Token {
        self.tokens[self.idx]
    }

    pub(crate) fn kind(&self) -> TokenKind {
        self.cur().kind
    }

    /// Get current token's span start.
    #[inline]
    pub(crate) fn cur_start(&self) -> u32 {
        self.cur().span.start
    }

    /// Create a [`Span`] from provided `start` to end of previous token.
    #[inline]
    pub(crate) fn end_span(&self, start: u32) -> Span {
        Span::new(start, self.tokens[self.idx - 1].span.end)
    }

    pub(crate) fn nth_kind(&self, n: usize) -> TokenKind {
        self.tokens.get(self.idx + n).map_or(TokenKind::Eof, |t| t.kind)
    }

    /// Whether tokens `n` and `n + 1` touch, for reconstructing right shifts.
    pub(crate) fn adjacent(&self, n: usize) -> bool {
        match (self.tokens.get(self.idx + n), self.tokens.get(self.idx + n + 1)) {
            (Some(a), Some(b)) => a.span.end == b.span.start,
            _ => false,
        }
    }

    pub(crate) fn bump(&mut self) -> Token {
        let token = self.cur();
        if token.kind != TokenKind::Eof {
            self.idx += 1;
        }
        token
    }

    pub(crate) fn eat(&mut self, kind: TokenKind) -> Option<Token> {
        (self.kind() == kind).then(|| self.bump())
    }

    /// Cold path for expect failures - separated to improve branch prediction
    #[cold]
    #[inline(never)]
    fn handle_expect_failure(&mut self, expected_kind: TokenKind) {
        let Token { kind, span } = self.cur();
        self.set_fatal_error(diagnostics::expected_token(expected_kind, kind, span));
    }

    #[inline]
    pub(crate) fn expect(&mut self, kind: TokenKind) -> Token {
        if self.kind() != kind {
            self.handle_expect_failure(kind);
        }
        self.bump()
    }

    /// Expect the delimiter that closes `opening_span`, labeling the opener when it is missing.
    #[inline]
    pub(crate) fn expect_closing(&mut self, kind: TokenKind, opening_span: Span) {
        if self.kind() != kind {
            let Token { kind: found, span } = self.cur();
            let error = diagnostics::expected_closing(kind, found, span, opening_span);
            self.set_fatal_error(error);
        }
        self.bump();
    }

    /// Expect the `:` before a conditional's false branch, labeling the `?` when it is missing.
    #[inline]
    pub(crate) fn expect_conditional_alternative(&mut self, question_span: Span) {
        if self.kind() != TokenKind::Colon {
            let Token { kind: found, span } = self.cur();
            let error = diagnostics::expected_conditional_alternative(found, span, question_span);
            self.set_fatal_error(error);
        }
        self.bump();
    }

    /// Consume an identifier, including contextual keywords (JLS §3.9).
    #[inline]
    pub(crate) fn expect_identifier(&mut self, what: &'static str) -> Token {
        if !self.kind().is_identifier() {
            self.handle_expect_identifier_failure(what);
        }
        self.bump()
    }

    #[cold]
    #[inline(never)]
    fn handle_expect_identifier_failure(&mut self, what: &'static str) {
        let Token { kind, span } = self.cur();
        let error = if kind.is_reserved_keyword() {
            diagnostics::identifier_reserved_word(what, kind, span)
        } else {
            diagnostics::expected(what, span)
        };
        self.set_fatal_error(error);
    }
}
