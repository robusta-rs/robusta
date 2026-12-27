// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_parser/src/list.rs

//! Combinators for parsing lists of syntax elements.

use super::*;

impl<'a> Parser<'a> {
    /// Collect a parser list with one exact allocation for up to four elements.
    /// Small elements in longer lists use a separate buffer before spilling into the arena.
    ///
    /// Modifiers, formal parameters, and declarators are pushed into the arena instead: these
    /// lists are frequent, and moving their large elements through the stack is slower.
    #[inline]
    pub(crate) fn collect_list<T>(
        &mut self,
        mut next: impl FnMut(&mut Self) -> Option<T>,
    ) -> Vec<'a, T> {
        let Some(first) = next(self) else { return Vec::new_in(self) };
        let Some(second) = next(self) else { return Vec::from_value_in(first, self) };
        let Some(third) = next(self) else {
            return Vec::from_array_in([first, second], self);
        };
        let Some(fourth) = next(self) else {
            return Vec::from_array_in([first, second, third], self);
        };
        let Some(fifth) = next(self) else {
            return Vec::from_array_in([first, second, third, fourth], self);
        };
        let prefix = [first, second, third, fourth, fifth];
        if size_of::<T>() <= 16 {
            return self.collect_long_list(prefix, next);
        }
        let mut list = Vec::with_capacity_in(8, self);
        list.extend(prefix);
        while let Some(element) = next(self) {
            list.push(element);
        }
        list
    }

    /// Buffer small list elements separately from the common short-list path so
    /// recursive parsing only pays for this stack space when a list is longer.
    #[inline(never)]
    fn collect_long_list<T>(
        &mut self,
        prefix: [T; 5],
        mut next: impl FnMut(&mut Self) -> Option<T>,
    ) -> Vec<'a, T> {
        let mut tail: [Option<T>; 11] = std::array::from_fn(|_| None);
        for (index, slot) in tail.iter_mut().enumerate() {
            let Some(element) = next(self) else {
                let mut list = Vec::with_capacity_in(5 + index, self);
                list.extend(prefix);
                list.extend(tail.into_iter().flatten());
                return list;
            };
            *slot = Some(element);
        }
        let extra = next(self);
        let mut list = Vec::with_capacity_in(if extra.is_some() { 32 } else { 16 }, self);
        list.extend(prefix);
        list.extend(tail.into_iter().flatten());
        if let Some(extra) = extra {
            list.push(extra);
            while let Some(element) = next(self) {
                list.push(element);
            }
        }
        list
    }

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
        self.collect_list(|parser| {
            loop {
                match parser.kind() {
                    TokenKind::RBrace | TokenKind::Eof => return None,
                    TokenKind::Case | TokenKind::Default if in_switch_group => return None,
                    _ => {}
                }
                let item = parse_item(parser);
                if !parser.has_fatal_error() {
                    return Some(item);
                }
                parser.recover_body_item(in_switch_group);
            }
        })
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
        let mut finished = self.kind() == close;
        let items = self.collect_list(|parser| {
            if finished {
                return None;
            }
            let item = parse_item(parser);
            finished = parser.eat(TokenKind::Comma).is_none();
            Some(item)
        });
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
        let mut first = true;
        let mut finished = self.has_fatal_error();
        self.collect_list(|parser| {
            while !finished {
                if first {
                    first = false;
                } else if parser.eat(separator).is_none() {
                    if !parser.recovery_enabled {
                        return None;
                    }
                    let Token { kind, span } = parser.cur();
                    parser.set_fatal_error(diagnostics::expected_token(separator, kind, span));
                    parser.recover_list_item(separator, &mut at_end);
                    if parser.eat(separator).is_none() && !at_end(parser) {
                        return None;
                    }
                }
                let item = parse_item(parser);
                let malformed = parser.has_fatal_error();
                if malformed {
                    parser.recover_list_item(separator, &mut at_end);
                }
                finished = at_end(parser) || parser.kind() == TokenKind::Eof;
                if !malformed {
                    return Some(item);
                }
            }
            None
        })
    }
}
