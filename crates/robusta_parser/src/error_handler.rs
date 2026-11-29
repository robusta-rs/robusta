// Adapted from https://github.com/oxc-project/oxc/blob/ee7d14d6c40d03b0f287bc66834bdf4ec95167ca/crates/oxc_parser/src/error_handler.rs

//! Error recording and recovery

use super::*;

/// Fatal parsing error.
pub struct FatalError {
    /// The fatal error
    pub error: ParserDiagnostic,
    /// Length of `errors` at time fatal error is recorded
    pub errors_len: usize,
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

impl Parser<'_> {
    pub(crate) fn expected_error(&self, what: &'static str) -> ParserDiagnostic {
        diagnostics::expected(what, self.cur().span)
    }

    /// Suppress duplicate diagnostics and cascades within lexer error spans.
    /// An error at a merge conflict marker stops parsing instead.
    pub(crate) fn record_error(&mut self, diagnostic: ParserDiagnostic) {
        let span = diagnostic.primary_span();
        if let Ok(idx) = self.tokens.binary_search_by_key(&span.start, |token| token.span.start)
            && let Some(start_span) = self.merge_conflict_marker(idx)
        {
            let (middle_span, end_span) = self.find_merge_conflict_markers(idx);
            let error = diagnostics::merge_conflict_marker(start_span, middle_span, end_span);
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

    /// Move the cursor to end of file.
    #[cold]
    fn set_fatal_error(&mut self, error: ParserDiagnostic) {
        if self.fatal_error.is_none() {
            self.idx = self.tokens.len() - 1;
            self.fatal_error = Some(FatalError { error, errors_len: self.errors.len() });
        }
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

    /// Recover through `;`, preserving `}` and optionally switch labels.
    pub(crate) fn recover_body_item(&mut self, stop_at_switch_label: bool) {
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

    /// Recover a top-level declaration, balancing braces to skip nested declarations.
    pub(crate) fn recover_top_level_declaration(&mut self) -> bool {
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

    pub(crate) fn recover_list_item(
        &mut self,
        separator: TokenKind,
        at_end: &mut impl FnMut(&Self) -> bool,
    ) {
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
    /// Check if token `idx` looks like a merge conflict marker.
    ///
    /// Detects the following Git conflict markers:
    /// - `<<<<<<<` - Start marker (ours)
    /// - `=======` - Middle separator
    /// - `>>>>>>>` - End marker (theirs)
    /// - `|||||||` - Diff3 format (common ancestor)
    ///
    /// Returns the span of the marker if detected, None otherwise.
    ///
    /// Git conflict markers always appear at the start of a line, which prevents false
    /// positives from operator sequences in valid code (e.g., `a << << b`). The first token
    /// is always on a new line. Markers inside comments, strings, and text blocks are never
    /// tokens.
    fn merge_conflict_marker(&self, idx: usize) -> Option<Span> {
        let span = self.tokens[idx].span;
        if let Some(previous) = idx.checked_sub(1) {
            let gap = &self.source[self.tokens[previous].span.end as usize..span.start as usize];
            if !gap.contains(['\n', '\r']) {
                return None;
            }
        }

        let remaining = &self.source[span.start as usize..];

        // Check for each conflict marker pattern (all are exactly 7 ASCII characters)
        if remaining.starts_with("<<<<<<<")
            || remaining.starts_with("=======")
            || remaining.starts_with(">>>>>>>")
            || remaining.starts_with("|||||||")
        {
            return Some(Span::sized(span.start, 7));
        }

        None
    }

    /// Scans forward from the marker at token `idx` to find the middle and end markers
    /// of a merge conflict.
    ///
    /// The diff3 marker (`|||||||`) is recognized but not returned, as it appears between
    /// the start and middle markers and doesn't need separate labeling in the diagnostic.
    ///
    /// Returns `(middle_span, end_span)` where:
    /// - `middle_span` is the location of `=======` (if found)
    /// - `end_span` is the location of `>>>>>>>` (if found)
    ///
    /// # Nested Conflicts
    ///
    /// If nested conflict markers are encountered (e.g., a conflict within a conflict),
    /// this function returns the first complete set of markers found. The parser stops
    /// at the first conflict, so nested conflicts won't be fully analyzed until the outer
    /// conflict is resolved.
    fn find_merge_conflict_markers(&self, idx: usize) -> (Option<Span>, Option<Span>) {
        let mut middle_span = None;
        for idx in idx + 1..self.tokens.len() {
            let Some(marker_span) = self.merge_conflict_marker(idx) else {
                continue;
            };
            let remaining = &self.source[marker_span.start as usize..];
            if remaining.starts_with("=======") && middle_span.is_none() {
                // Found middle marker
                middle_span = Some(marker_span);
            } else if remaining.starts_with(">>>>>>>") {
                // Found end marker
                return (middle_span, Some(marker_span));
            }
            // Skip other markers (like diff3 `|||||||` or nested start markers `<<<<<<<`)
        }
        (middle_span, None)
    }
}
