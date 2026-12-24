// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/list.rs

//! Combinators for parsing lists of syntax elements.

use super::*;

impl<'a> Parser<'a> {
    /// Parse a `{ }` list of items without separators: statements, members, or module directives.
    pub(crate) fn braced_list<T>(
        &mut self,
        open_what: &'static str,
        close_what: &'static str,
        parse_item: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<'a, T>> {
        let open = self.expect(TokenKind::LBrace, open_what)?.span;
        let items = self.body_items(false, parse_item)?;
        self.expect_closing(TokenKind::RBrace, close_what, open)?;
        Ok(items)
    }

    /// Parse items up to `}`, or up to the next label in a switch group, skipping malformed ones.
    pub(crate) fn body_items<T>(
        &mut self,
        in_switch_group: bool,
        mut parse_item: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<'a, T>> {
        let mut items = Vec::new_in(self);
        loop {
            match self.kind() {
                TokenKind::RBrace | TokenKind::Eof => break,
                TokenKind::Case | TokenKind::Default if in_switch_group => break,
                _ => {}
            }
            match parse_item(self) {
                Ok(item) => items.push(item),
                Err(error) => self.recover_body_item(error, in_switch_group)?,
            }
        }
        Ok(items)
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
