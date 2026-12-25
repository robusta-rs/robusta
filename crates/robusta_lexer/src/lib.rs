// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/lexer/mod.rs
use memchr::memmem::Finder;
use robusta_diagnostics::RobustaDiagnostic;
use robusta_span::Span;

mod byte_handlers;
mod comment;
mod diagnostics;
mod identifier;
mod keyword;
mod kind;
mod numeric;
mod punctuation;
mod search;
mod string;
mod token;
mod tokens;
mod trivia_builder;
mod unicode;
mod whitespace;

use byte_handlers::token_handlers::TOKEN_HANDLERS;
pub use kind::TokenKind;
pub use string::string_literal_value;
pub use token::Token;
pub use tokens::LexResult;
use trivia_builder::TriviaBuilder;
pub use unicode::{Translated, translate};

// Adapted from https://github.com/oxc-project/oxc/blob/83b64d85084d774a02e373d433d9181d536b5567/crates/oxc_parser/src/lib.rs
/// Maximum length of source which can be tokenized (in bytes).
/// ~4 GiB on 64-bit systems, ~2 GiB on 32-bit systems.
// Length is constrained by 2 factors:
// 1. `Span`'s `start` and `end` are `u32`s, which limits length to `u32::MAX` bytes.
// 2. Rust's allocator APIs limit allocations to `isize::MAX`.
pub const MAX_LEN: usize = if size_of::<usize>() >= 8 {
    // 64-bit systems
    u32::MAX as usize
} else {
    // 32-bit or 16-bit systems
    isize::MAX as usize
};

/// Do not extrapolate the corpus token-density estimate to unusually large,
/// sparse files. The token vector still grows normally beyond this reserve.
const TOKEN_RESERVE_SOURCE_LIMIT: usize = 1024 * 1024;

/// The UTF-8 byte-order mark accepted only at the start of a source file.
const UTF8_BOM: &str = "\u{feff}";

/// Number of bytes which are always available to read from the position passed to a token handler.
const TOKEN_HANDLER_MIN_BYTES: usize = 2;

/// Convert a byte offset into span coordinates.
///
/// All offsets index into a source (or its cooked Unicode translation, which
/// is never longer) already admitted by the `MAX_LEN` check in [`tokenize`].
#[inline]
pub(crate) fn offset32(offset: usize) -> u32 {
    // Cannot overflow `u32` because of the `MAX_LEN` check in `tokenize`.
    #[expect(clippy::cast_possible_truncation)]
    let offset = offset as u32;
    offset
}

/// Build a span from byte offsets admitted by the `MAX_LEN` check.
#[inline]
pub(crate) fn span32(start: usize, end: usize) -> Span {
    Span::new(offset32(start), offset32(end))
}

/// Tokenize `source` into significant tokens plus a trivia side-table.
///
/// Unicode escapes are translated first (JLS §3.3); the byte-indexed lexer then
/// runs over the cooked text, and every span is mapped back to original-source
/// coordinates so downstream spellings stay verbatim.
///
/// A leading UTF-8 byte-order mark is skipped as an encoding marker. Token and
/// diagnostic spans still index the original source, including its three bytes.
///
/// A source longer than [`MAX_LEN`] is not tokenized at all: the result carries
/// only an end-of-file token and a fatal diagnostic, so span coordinates can
/// never overflow their `u32` fields.
pub fn tokenize(source: &str) -> LexResult {
    if source.len() > MAX_LEN {
        return overlong_source();
    }
    let initial_offset = if source.starts_with(UTF8_BOM) { UTF8_BOM.len() } else { 0 };
    let translated = unicode::translate(source);
    let mut result = Lexer::new(&translated.cooked, initial_offset).run();
    if translated.has_span_map() {
        let mut spans = translated.ordered_span_mapper();
        let mut identifier_names = std::mem::take(&mut result.identifier_names);
        for token in &mut result.tokens {
            let cooked = token.span;
            token.span = spans.map_span(cooked);
            // Cooked names use original offsets, including after preceding escapes.
            if token.kind.is_identifier() {
                let name = identifier_names.remove(&cooked.start).or_else(|| {
                    (cooked.size() != token.span.size())
                        .then(|| cooked.source_text(&translated.cooked).to_owned())
                });
                if let Some(name) = name {
                    result.identifier_names.insert(token.span.start, name);
                }
            }
        }
        translated.map_spans_in_order(result.comments.iter_mut().map(|comment| &mut comment.span));
        for comment in &mut result.comments {
            comment.attached_to = translated.map_offset(comment.attached_to);
        }
        for error in &mut result.errors {
            error.map_spans(|span| translated.map_span(span));
        }
    }
    // Translation errors already carry original spans. The parser sorts the combined list.
    result.errors.extend(translated.errors);
    result
}

#[cold]
fn overlong_source() -> LexResult {
    LexResult {
        tokens: vec![Token { kind: TokenKind::Eof, span: Span::empty(0) }],
        identifier_names: rustc_hash::FxHashMap::default(),
        comments: Vec::new(),
        errors: vec![diagnostics::source_too_long()],
    }
}

struct Lexer<'a> {
    text: &'a str,
    src: &'a [u8],
    pos: usize,
    /// Start of the token or trivia which a byte handler is reading.
    token_start: usize,
    tokens: Vec<Token>,
    identifier_names: rustc_hash::FxHashMap<u32, String>,
    trivia_builder: TriviaBuilder,
    errors: Vec<RobustaDiagnostic>,
    multi_line_comment_end_finder: Option<Finder<'static>>,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str, initial_offset: usize) -> Self {
        debug_assert!(source.is_char_boundary(initial_offset));
        Self {
            text: source,
            src: source.as_bytes(),
            pos: initial_offset,
            token_start: initial_offset,
            // Corpus Java source averages one token per 7.5 bytes. Reserve
            // conservatively to reduce geometric growth, capped for large
            // sparse files.
            tokens: Vec::with_capacity(source.len().min(TOKEN_RESERVE_SOURCE_LIMIT) / 6 + 1),
            identifier_names: rustc_hash::FxHashMap::default(),
            trivia_builder: TriviaBuilder::new(),
            errors: Vec::new(),
            multi_line_comment_end_finder: None,
        }
    }

    fn run(mut self) -> LexResult {
        // Token handlers rely on a previous token having reset the state of `trivia_builder`.
        self.next_token_after_trivia();
        while self.src.len() - self.pos > TOKEN_HANDLER_MIN_BYTES {
            self.next_token();
        }
        while self.pos < self.src.len() {
            self.next_token_after_trivia();
        }
        self.token_start = self.pos;
        self.push_token(TokenKind::Eof);
        LexResult {
            tokens: self.tokens,
            identifier_names: self.identifier_names,
            comments: self.trivia_builder.comments,
            errors: self.errors,
        }
    }

    /// Read the next token, where more than `TOKEN_HANDLER_MIN_BYTES` bytes of source remain.
    ///
    /// This only contains what most tokens need: skip one space, then either complete
    /// a single-byte token, or call a token handler.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn next_token(&mut self) {
        let mut pos = self.pos;
        let mut byte = self.src[pos];
        if byte == b' ' {
            pos += 1;
            byte = self.src[pos];
        }
        if let Some(kind) = byte_handlers::single_byte_token(byte) {
            self.pos = pos + 1;
            return self.finish_fresh_token(kind, pos);
        }
        TOKEN_HANDLERS[byte as usize](self, pos);
    }

    /// Read the next token, starting from the current position of source.
    /// At the end of the source there is none.
    ///
    /// Token handlers continue here once they have skipped whitespace or a comment.
    #[inline(never)]
    fn next_token_after_trivia(&mut self) {
        while let Some(byte) = self.peek() {
            self.token_start = self.pos;
            let kind = self.handle_byte(byte);
            if kind != TokenKind::Skip {
                return self.push_token(kind);
            }
        }
    }

    /// Finish a token which starts at `start` and ends at the current position,
    /// where no comments were seen between the previous token and it.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn finish_fresh_token(&mut self, kind: TokenKind, start: usize) {
        #[cfg(debug_assertions)]
        self.assert_byte_handler_produces_token(kind, start);

        if self.tokens.len() == self.tokens.capacity() {
            return self.finish_fresh_token_and_grow(kind, start);
        }
        let token = Token { kind, span: span32(start, self.pos) };
        self.tokens.push(token);
        self.trivia_builder.set_previous_token(token);
    }

    /// Growing `tokens` out of line lets token handlers do without a stack frame.
    #[cold]
    #[inline(never)]
    fn finish_fresh_token_and_grow(&mut self, kind: TokenKind, start: usize) {
        self.token_start = start;
        self.push_token(kind);
    }

    /// Check that the byte handler for the first byte of a token produces that same token.
    ///
    /// Code which finishes a token with `finish_fresh_token` decides for itself where the token
    /// ends, and what kind it is. Byte handlers lex the same token where it follows a comment
    /// or other trivia, so the two must agree.
    #[cfg(debug_assertions)]
    fn assert_byte_handler_produces_token(&mut self, kind: TokenKind, start: usize) {
        let end = self.pos;
        let token_start = self.token_start;
        let error_count = self.errors.len();

        self.pos = start;
        self.token_start = start;
        let byte_handler_kind = self.handle_byte(self.src[start]);

        assert_eq!(
            (byte_handler_kind, self.pos),
            (kind, end),
            "Byte handler lexes a different token"
        );
        assert_eq!(self.errors.len(), error_count, "Byte handler reports an error for the token");

        self.token_start = token_start;
    }

    /// Finish a token which starts at `token_start` and ends at the current position.
    #[inline]
    fn push_token(&mut self, kind: TokenKind) {
        let token = Token { kind, span: span32(self.token_start, self.pos) };
        self.tokens.push(token);
        self.trivia_builder.handle_token(token);
    }

    #[inline]
    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    #[inline]
    fn peek2(&self) -> Option<u8> {
        self.src.get(self.pos + 1).copied()
    }

    /// Span from the start of the current token to the current position.
    fn unterminated_range(&self) -> Span {
        span32(self.token_start, self.pos)
    }

    /// Peek the next byte, and advance the current position if it matches the given ASCII char.
    #[inline]
    fn next_ascii_byte_eq(&mut self, b: u8) -> bool {
        debug_assert!(b.is_ascii());
        let matches = self.peek() == Some(b);
        self.pos += usize::from(matches);
        matches
    }

    fn bump_char(&mut self) {
        let ch = self.peek_char().unwrap();
        self.pos += ch.len_utf8();
    }

    fn peek_char(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }
}
