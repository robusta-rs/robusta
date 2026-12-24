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

    #[inline]
    pub(crate) fn expect(&mut self, kind: TokenKind, what: &'static str) -> Result<Token> {
        if self.kind() == kind { Ok(self.bump()) } else { Err(self.expected_error(what)) }
    }

    /// Expect the delimiter that closes `opening_span`, labeling the opener when it is missing.
    #[inline]
    pub(crate) fn expect_closing(
        &mut self,
        kind: TokenKind,
        what: &'static str,
        opening_span: Span,
    ) -> Result<Token> {
        if self.kind() == kind {
            Ok(self.bump())
        } else {
            Err(diagnostics::expected_closing(what, self.cur().span, opening_span))
        }
    }

    /// Expect the `:` before a conditional's false branch, labeling the `?` when it is missing.
    #[inline]
    pub(crate) fn expect_conditional_alternative(&mut self, question_span: Span) -> Result<Token> {
        if self.kind() == TokenKind::Colon {
            Ok(self.bump())
        } else {
            Err(diagnostics::expected_conditional_alternative(self.cur().span, question_span))
        }
    }

    /// Consume an identifier, including contextual keywords (JLS §3.9).
    #[inline]
    pub(crate) fn expect_identifier(&mut self, what: &'static str) -> Result<Token> {
        if self.kind().is_identifier() { Ok(self.bump()) } else { Err(self.expected_error(what)) }
    }

    /// Temporarily set [`Self::in_case_label`] while running `parse`.
    pub(crate) fn with_case_label<T>(
        &mut self,
        value: bool,
        parse: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let in_case_label = std::mem::replace(&mut self.in_case_label, value);
        let result = parse(self);
        self.in_case_label = in_case_label;
        result
    }
}
