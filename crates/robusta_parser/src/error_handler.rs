// Adapted from https://github.com/oxc-project/oxc/blob/ee7d14d6c40d03b0f287bc66834bdf4ec95167ca/crates/oxc_parser/src/error_handler.rs
// Adapted from https://github.com/rust-lang/rust/blob/f516a2cf64d7968acca0ca006efd395506af700e/compiler/rustc_parse/src/parser/diagnostics.rs

//! Error recording and recovery

use super::*;

/// Fatal parsing error.
pub struct FatalError<'a> {
    /// The fatal error
    pub error: ParserDiagnostic<'a>,
    /// Length of `errors` at time fatal error is recorded
    pub errors_len: usize,
    /// Index of the token at time fatal error is recorded, where recovery continues
    pub idx: usize,
}

/// Recovery action for [`Parser::skip_balanced_until`].
enum SkipAction {
    /// Keep skipping.
    Continue,
    /// Leave the boundary token for the caller.
    StopBefore,
    /// Consume the boundary token.
    StopAfter,
}

impl<'a> Parser<'a> {
    /// Suppress duplicate diagnostics and cascades within lexer error spans.
    /// An error at the start of a merge conflict stops parsing instead.
    pub(crate) fn record_error(&mut self, diagnostic: ParserDiagnostic<'a>) {
        let span = diagnostic.primary_span();
        if let Ok(idx) = self.tokens.binary_search_by_key(&span.start, |token| token.span.start)
            && let Some(start_span) = self.merge_conflict_marker(idx, b'<')
        {
            let (base_span, middle_span, end_span) =
                self.find_merge_conflict_markers(idx, start_span);
            let error =
                diagnostics::merge_conflict_marker(start_span, base_span, middle_span, end_span);
            self.set_fatal_error(error);
            return;
        }
        let diagnostic_start = span.start;
        let is_lexical_cascade = self.lexical_error_spans.iter().any(|lexical| {
            lexical.start == diagnostic_start
                || (lexical.start <= diagnostic_start && diagnostic_start < lexical.end)
        });
        let is_duplicate = self.errors.iter().any(|existing| existing.same_identity(&diagnostic));
        if !is_lexical_cascade && !is_duplicate {
            self.errors.push(diagnostic);
        }
    }

    /// Move the cursor to end of file, where every list ends, until the error is recovered from.
    #[cold]
    pub(crate) fn set_fatal_error(&mut self, error: ParserDiagnostic<'a>) {
        if self.fatal_error.is_none() {
            self.fatal_error =
                Some(FatalError { error, errors_len: self.errors.len(), idx: self.idx });
            self.idx = self.tokens.len() - 1;
        }
    }

    #[cold]
    pub(crate) fn fatal_error<T: Dummy<'a>>(&mut self, error: ParserDiagnostic<'a>) -> T {
        self.set_fatal_error(error);
        Dummy::dummy(self.allocator())
    }

    #[inline]
    pub(crate) fn has_fatal_error(&self) -> bool {
        self.fatal_error.is_some()
    }

    /// Take the fatal error and move the cursor back to it. Leave the error when recovery is off.
    fn take_recoverable_error(&mut self) -> Option<ParserDiagnostic<'a>> {
        if !self.recovery_enabled {
            return None;
        }
        let FatalError { error, errors_len, idx } = self.fatal_error.take()?;
        self.errors.truncate(errors_len);
        self.idx = idx;
        Some(error)
    }

    /// Skip with balanced `()`/`[]`/`{}` counters, saturating unmatched closers.
    /// The predicate receives whether nesting is zero and controls boundary consumption.
    /// Always stop at EOF.
    fn skip_balanced_until(&mut self, mut stop: impl FnMut(&Self, bool) -> SkipAction) {
        let mut parens = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        loop {
            if self.kind() == TokenKind::Eof {
                return;
            }
            let at_outer_level = parens == 0 && brackets == 0 && braces == 0;
            match stop(self, at_outer_level) {
                SkipAction::StopBefore => return,
                SkipAction::StopAfter => {
                    self.bump();
                    return;
                }
                SkipAction::Continue => {}
            }
            match self.kind() {
                TokenKind::LParen => parens += 1,
                TokenKind::RParen => parens = parens.saturating_sub(1),
                TokenKind::LBracket => brackets += 1,
                TokenKind::RBracket => brackets = brackets.saturating_sub(1),
                TokenKind::LBrace => braces += 1,
                TokenKind::RBrace => braces = braces.saturating_sub(1),
                _ => {}
            }
            self.bump();
        }
    }

    /// Record a body item's error and skip through `;`, preserving `}` and optionally switch labels.
    #[cold]
    pub(crate) fn recover_body_item(&mut self, stop_at_switch_label: bool) {
        let Some(error) = self.take_recoverable_error() else { return };
        self.record_error(error);
        self.skip_balanced_until(|parser, at_outer_level| {
            if !at_outer_level {
                return SkipAction::Continue;
            }
            match parser.kind() {
                TokenKind::RBrace => SkipAction::StopBefore,
                TokenKind::Case | TokenKind::Default if stop_at_switch_label => {
                    SkipAction::StopBefore
                }
                TokenKind::Semicolon => SkipAction::StopAfter,
                _ => SkipAction::Continue,
            }
        });
    }

    /// Record a top-level declaration's error and skip the declaration.
    /// The error stays fatal when nothing ends the declaration.
    #[cold]
    pub(crate) fn recover_top_level_declaration(&mut self) {
        let Some(error) = self.take_recoverable_error() else { return };
        if self.skip_top_level_declaration() {
            self.record_error(error);
        } else {
            self.set_fatal_error(error);
        }
    }

    /// Skip a top-level declaration, balancing braces to skip nested declarations.
    fn skip_top_level_declaration(&mut self) -> bool {
        let start = self.idx;
        let mut braces = 0usize;
        loop {
            if self.kind() == TokenKind::Eof {
                return false;
            }
            if braces == 0 && self.idx > start && self.at_type_declaration_start_with_modifiers() {
                return true;
            }
            match self.kind() {
                TokenKind::Semicolon if braces == 0 => {
                    self.bump();
                    return true;
                }
                TokenKind::LBrace => braces += 1,
                TokenKind::RBrace if braces == 1 => {
                    self.bump();
                    return true;
                }
                TokenKind::RBrace => braces = braces.saturating_sub(1),
                _ => {}
            }
            self.bump();
        }
    }

    /// Record a list item's error and skip to the next separator or boundary.
    #[cold]
    pub(crate) fn recover_list_item(
        &mut self,
        separator: TokenKind,
        at_end: &mut impl FnMut(&Self) -> bool,
    ) {
        let Some(error) = self.take_recoverable_error() else { return };
        self.record_error(error);
        self.skip_balanced_until(|parser, at_outer_level| {
            if at_outer_level && (parser.kind() == separator || at_end(parser)) {
                SkipAction::StopBefore
            } else {
                SkipAction::Continue
            }
        });
    }
}

// ==================== Merge Conflict Marker Detection ====================
//
// Git merge conflict markers detection.
//
// This provides enhanced diagnostics when the parser encounters Git merge conflict markers
// (e.g., `<<<<<<<`, `=======`, `>>>>>>>`). Instead of showing a generic "expected" error,
// we detect these patterns and provide helpful guidance on how to resolve the conflict.
impl Parser<'_> {
    /// Check if token `idx` is a merge conflict marker, a run of at least 7 `marker` bytes:
    /// - `<<<<<<<` - Start marker (ours)
    /// - `|||||||` - Diff3 format (common ancestor)
    /// - `=======` - Middle separator
    /// - `>>>>>>>` - End marker (theirs)
    ///
    /// Returns the span of the marker if detected, None otherwise.
    ///
    /// Git writes markers in the first column, which prevents false positives from operator
    /// sequences in valid code (e.g., `a << << b`). Markers inside comments, strings, and text
    /// blocks are never tokens.
    fn merge_conflict_marker(&self, idx: usize, marker: u8) -> Option<Span> {
        let start = self.tokens[idx].span.start;
        let (before, remaining) = self.source.split_at(start as usize);
        if !matches!(before, "" | "\u{feff}") && !before.ends_with(['\n', '\r']) {
            return None;
        }
        let len = remaining.bytes().take_while(|&byte| byte == marker).count();
        // Cannot overflow `u32`: `ValidSource::new` rejects sources longer than `MAX_LEN`.
        #[expect(clippy::cast_possible_truncation)]
        (len >= 7).then(|| Span::sized(start, len as u32))
    }

    /// Scans forward from the start marker at token `idx` to find the conflict's other markers.
    ///
    /// Returns `(base_span, middle_span, end_span)` where:
    /// - `base_span` is the location of `|||||||` (if found)
    /// - `middle_span` is the location of `=======` (if found)
    /// - `end_span` is the location of `>>>>>>>` (if found)
    ///
    /// # Nested Conflicts
    ///
    /// Git writes longer markers for a conflict nested inside another, so a marker belongs to
    /// this conflict only where it is as long as the start marker.
    fn find_merge_conflict_markers(
        &self,
        idx: usize,
        start_span: Span,
    ) -> (Option<Span>, Option<Span>, Option<Span>) {
        let mut base_span = None;
        let mut middle_span = None;
        for idx in idx + 1..self.tokens.len() {
            let find = |marker| {
                self.merge_conflict_marker(idx, marker)
                    .filter(|span| span.size() == start_span.size())
            };
            base_span = find(b'|').or(base_span);
            middle_span = find(b'=').or(middle_span);
            let end_span = find(b'>');
            if end_span.is_some() {
                return (base_span, middle_span, end_span);
            }
        }
        (base_span, middle_span, None)
    }
}
