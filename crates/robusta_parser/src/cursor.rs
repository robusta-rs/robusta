//! Token cursor

use super::*;

impl<'a> Parser<'a> {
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

    /// Expect the delimiter that closes a delimited list, naming `separator` too when it is legal
    /// and labeling the opener. At EOF, name the closer alone.
    #[inline]
    pub(crate) fn expect_list_closing(
        &mut self,
        kind: TokenKind,
        separator: Option<&'static str>,
        what: &'static str,
        opening_span: Span,
    ) -> Result<Token> {
        if self.kind() == kind {
            return Ok(self.bump());
        }
        let span = self.cur().span;
        Err(match separator {
            _ if self.kind() == TokenKind::Eof => diagnostics::expected(what, span),
            Some(separator) => {
                diagnostics::expected_closing_or_separator(separator, what, span, opening_span)
            }
            None => diagnostics::expected_closing(what, span, opening_span),
        })
    }

    /// Parse comma-separated items up to `close`, which may follow the opener directly, and consume
    /// the closer.
    pub(crate) fn delimited_list<T>(
        &mut self,
        close: TokenKind,
        what: &'static str,
        opening_span: Span,
        mut parse_item: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<'a, T>> {
        let mut items = Vec::new_in(self);
        if self.kind() != close {
            loop {
                items.push(parse_item(self)?);
                if self.eat(TokenKind::Comma).is_none() {
                    break;
                }
            }
        }
        self.expect_list_closing(close, Some("`,`"), what, opening_span)?;
        Ok(items)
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

    /// Parse a required list, recovering malformed items at separators or caller-supplied boundaries.
    pub(crate) fn separated_list<T>(
        &mut self,
        separator: TokenKind,
        mut at_end: impl FnMut(&Self) -> bool,
        mut parse_item: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<'a, T>> {
        let first = self.list_item(separator, &mut at_end, &mut parse_item)?;
        if at_end(self) || self.kind() == TokenKind::Eof {
            let mut items = Vec::with_capacity_in(1, self);
            items.extend(first);
            return Ok(items);
        }
        let mut items = Vec::with_capacity_in(2, self);
        items.extend(first);
        loop {
            if self.eat(separator).is_none() {
                if !self.recovery_enabled {
                    break;
                }
                self.record_error(diagnostics::message(
                    "expected `,` between list items",
                    self.cur().span,
                ));
                self.recover_list_item(separator, &mut at_end);
                if self.eat(separator).is_none() && !at_end(self) {
                    break;
                }
            }
            items.extend(self.list_item(separator, &mut at_end, &mut parse_item)?);
            if at_end(self) || self.kind() == TokenKind::Eof {
                break;
            }
        }
        Ok(items)
    }

    /// Parse one list item, or record its error and skip to the next separator or boundary.
    fn list_item<T>(
        &mut self,
        separator: TokenKind,
        at_end: &mut impl FnMut(&Self) -> bool,
        parse_item: &mut impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Option<T>> {
        match parse_item(self) {
            Ok(item) => Ok(Some(item)),
            Err(error) if self.recovery_enabled => {
                self.record_error(error);
                self.recover_list_item(separator, at_end);
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}
