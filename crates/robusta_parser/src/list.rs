// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/list.rs

//! Combinators for parsing lists of syntax elements.

use super::*;

impl<'a> Parser<'a> {
    /// Parse a `{ }` list of items without separators: statements, members, or module directives.
    pub(crate) fn braced_list<T>(&mut self, parse_item: impl FnMut(&mut Self) -> T) -> Vec<'a, T> {
        let open = self.expect(TokenKind::LBrace).span;
        let items = self.body_items(false, parse_item);
        self.expect_closing(TokenKind::RBrace, open);
        items
    }

    /// Parse items up to `}`, or up to the next label in a switch group, skipping malformed ones.
    pub(crate) fn body_items<T>(
        &mut self,
        in_switch_group: bool,
        mut parse_item: impl FnMut(&mut Self) -> T,
    ) -> Vec<'a, T> {
        let mut items = Vec::new_in(self);
        loop {
            match self.kind() {
                TokenKind::RBrace | TokenKind::Eof => break,
                TokenKind::Case | TokenKind::Default if in_switch_group => break,
                _ => {}
            }
            let item = parse_item(self);
            if self.has_fatal_error() {
                self.recover_body_item(in_switch_group);
            } else {
                items.push(item);
            }
        }
        items
    }

    /// Expect the delimiter that closes a delimited list, naming `separator` too when it is legal
    /// and labeling the opener. At EOF, name the closer alone.
    #[inline]
    pub(crate) fn expect_list_closing(
        &mut self,
        kind: TokenKind,
        separator: Option<TokenKind>,
        opening_span: Span,
    ) {
        if self.kind() != kind {
            let Token { kind: found, span } = self.cur();
            let error = match separator {
                _ if found == TokenKind::Eof => diagnostics::expected_token(kind, found, span),
                Some(separator) => diagnostics::expected_closing_or_separator(
                    kind,
                    separator,
                    found,
                    span,
                    opening_span,
                ),
                None => diagnostics::expected_closing(kind, found, span, opening_span),
            };
            self.set_fatal_error(error);
        }
        self.bump();
    }

    /// Parse comma-separated items up to `close`, which may follow the opener directly, and consume
    /// the closer.
    pub(crate) fn delimited_list<T>(
        &mut self,
        close: TokenKind,
        opening_span: Span,
        mut parse_item: impl FnMut(&mut Self) -> T,
    ) -> Vec<'a, T> {
        let mut items = Vec::new_in(self);
        if self.kind() != close {
            loop {
                items.push(parse_item(self));
                if self.eat(TokenKind::Comma).is_none() {
                    break;
                }
            }
        }
        self.expect_list_closing(close, Some(TokenKind::Comma), opening_span);
        items
    }

    /// Parse a required list, recovering malformed items at separators or caller-supplied boundaries.
    pub(crate) fn separated_list<T>(
        &mut self,
        separator: TokenKind,
        mut at_end: impl FnMut(&Self) -> bool,
        mut parse_item: impl FnMut(&mut Self) -> T,
    ) -> Vec<'a, T> {
        if self.has_fatal_error() {
            return Vec::new_in(self);
        }
        let first = self.list_item(separator, &mut at_end, &mut parse_item);
        if at_end(self) || self.kind() == TokenKind::Eof {
            let mut items = Vec::with_capacity_in(1, self);
            items.extend(first);
            return items;
        }
        let mut items = Vec::with_capacity_in(2, self);
        items.extend(first);
        loop {
            if self.eat(separator).is_none() {
                if !self.recovery_enabled {
                    break;
                }
                let Token { kind, span } = self.cur();
                self.set_fatal_error(diagnostics::expected_token(separator, kind, span));
                self.recover_list_item(separator, &mut at_end);
                if self.eat(separator).is_none() && !at_end(self) {
                    break;
                }
            }
            items.extend(self.list_item(separator, &mut at_end, &mut parse_item));
            if at_end(self) || self.kind() == TokenKind::Eof {
                break;
            }
        }
        items
    }

    /// Parse one list item, or record its error and skip to the next separator or boundary.
    fn list_item<T>(
        &mut self,
        separator: TokenKind,
        at_end: &mut impl FnMut(&Self) -> bool,
        parse_item: &mut impl FnMut(&mut Self) -> T,
    ) -> Option<T> {
        let item = parse_item(self);
        if self.has_fatal_error() {
            self.recover_list_item(separator, at_end);
            return None;
        }
        Some(item)
    }
}
