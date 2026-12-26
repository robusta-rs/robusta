use std::borrow::Cow;

use memchr::memchr;
use robusta_diagnostics::RobustaDiagnostic;
use robusta_span::Span;
use robusta_syntax::{
    identifier::is_identifier_start,
    unicode_escape::{scan_code_unit, unicode_escape},
};

use crate::{Lexer, TokenKind, diagnostics, offset32, span32};

// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/lexer/unicode.rs
impl Lexer<'_> {
    pub(super) fn unicode_char_handler(&mut self) -> TokenKind {
        if is_identifier_start(self.peek_char().unwrap()) {
            self.identifier_name_handler::<false>()
        } else {
            self.unexpected_character()
        }
    }

    /// Consume the whole character, so that its span does not split a UTF-8 sequence.
    #[cold]
    pub(super) fn unexpected_character(&mut self) -> TokenKind {
        let ch = self.peek_char().unwrap();
        self.bump_char();
        self.errors.push(diagnostics::unexpected_character(ch, self.unterminated_range()));
        TokenKind::Unknown
    }
}

/// Source after Unicode-escape translation, with a map back to original spans.
pub struct Translated<'a> {
    /// The cooked text the byte-indexed lexer runs over. Borrows the original
    /// verbatim when no eligible Unicode escape was translated.
    pub cooked: Cow<'a, str>,
    /// Run-start anchors `(cooked_offset, original_offset)`, ascending. Between
    /// anchors, cooked and original advance byte-for-byte, so an offset maps by
    /// adding the anchor's constant delta. Empty means the identity map.
    map: Vec<(u32, u32)>,
    /// Errors raised while translating (malformed escapes), in source order.
    pub errors: Vec<RobustaDiagnostic>,
}

impl Translated<'_> {
    /// Whether cooked offsets differ from their original-source offsets.
    pub(crate) fn has_span_map(&self) -> bool {
        !self.map.is_empty()
    }

    /// Where each character that an escape spells ends in the cooked text.
    pub fn escape_ends(&self) -> impl Iterator<Item = usize> {
        self.map.iter().skip(1).map(|&(cooked, _)| cooked as usize)
    }

    /// Map a cooked byte offset back to an original-source byte offset.
    pub fn map_offset(&self, cooked: u32) -> u32 {
        if self.map.is_empty() {
            return cooked;
        }
        // The last anchor at or before `cooked`; `map[0]` is `(0, 0)`, so a
        // non-empty map always has one.
        let idx = self.map.partition_point(|&(c, _)| c <= cooked) - 1;
        let (anchor_cooked, anchor_original) = self.map[idx];
        anchor_original + (cooked - anchor_cooked)
    }

    /// Map a cooked span back to original-source coordinates.
    pub(crate) fn map_span(&self, span: Span) -> Span {
        Span::new(self.map_offset(span.start), self.map_offset(span.end))
    }

    /// Map non-overlapping spans in source order with one forward anchor scan.
    ///
    /// The input endpoints must be nondecreasing: each span's start must be at
    /// or after the preceding span's end. Call this separately for independent
    /// ordered collections so each collection begins with a fresh anchor.
    pub(crate) fn map_spans_in_order<'span>(
        &self,
        spans: impl IntoIterator<Item = &'span mut Span>,
    ) {
        let mut mapper = self.ordered_span_mapper();
        for span in spans {
            *span = mapper.map_span(*span);
        }
    }

    pub(crate) fn ordered_span_mapper(&self) -> OrderedSpanMapper<'_> {
        OrderedSpanMapper { map: &self.map, anchor_idx: 0, previous_end: 0 }
    }
}

/// A forward cursor over the translation anchors for one ordered collection.
pub struct OrderedSpanMapper<'a> {
    map: &'a [(u32, u32)],
    anchor_idx: usize,
    previous_end: u32,
}

impl OrderedSpanMapper<'_> {
    pub(crate) fn map_span(&mut self, cooked: Span) -> Span {
        debug_assert!(
            self.previous_end <= cooked.start,
            "ordered span mapping requires non-overlapping spans in source order"
        );
        debug_assert!(cooked.start <= cooked.end, "span endpoints must be ordered");
        self.previous_end = cooked.end;
        if self.map.is_empty() {
            return cooked;
        }
        Span::new(self.map_offset(cooked.start), self.map_offset(cooked.end))
    }

    #[inline]
    fn map_offset(&mut self, cooked: u32) -> u32 {
        while self.anchor_idx + 1 < self.map.len() && self.map[self.anchor_idx + 1].0 <= cooked {
            self.anchor_idx += 1;
        }
        let (anchor_cooked, anchor_original) = self.map[self.anchor_idx];
        anchor_original + (cooked - anchor_cooked)
    }
}

/// A Unicode escape (JLS §3.3).
enum UnicodeEscape {
    /// One escape, or the two escapes of a surrogate pair.
    CodePoint(char),
    /// An unpaired surrogate, which no `char` holds.
    LoneSurrogate,
    /// Fewer than four hex digits after the `u`s.
    Malformed,
}

/// Translate Unicode escapes in `source` ahead of lexing.
pub fn translate(source: &str) -> Translated<'_> {
    let bytes = source.as_bytes();
    let mut cooked = String::new();
    let mut map = Vec::new();
    let mut errors = Vec::new();
    // End of the source which is already in `cooked`
    let mut copied = 0;
    let mut pos = 0;
    while let Some(offset) = memchr(b'\\', &bytes[pos..]) {
        let start = pos + offset;
        match bytes.get(start + 1) {
            Some(b'u') => {}
            // The second backslash of `\\` cannot begin an escape.
            Some(b'\\') => {
                pos = start + 2;
                continue;
            }
            _ => {
                pos = start + 1;
                continue;
            }
        }
        let (escape, end) = scan_escape(bytes, start);
        match escape {
            UnicodeEscape::CodePoint(ch) => {
                if map.is_empty() {
                    cooked.reserve(source.len());
                    map.push((0, 0));
                }
                cooked.push_str(&source[copied..start]);
                cooked.push(ch);
                map.push((offset32(cooked.len()), offset32(end)));
                copied = end;
            }
            // Left as written, for the next copy to include
            UnicodeEscape::LoneSurrogate => {}
            UnicodeEscape::Malformed => {
                errors.push(diagnostics::invalid_unicode_escape(span32(start, end)));
            }
        }
        pos = end;
    }

    if map.is_empty() {
        return Translated { cooked: Cow::Borrowed(source), map, errors };
    }
    cooked.push_str(&source[copied..]);
    Translated { cooked: Cow::Owned(cooked), map, errors }
}

/// Decode the escape whose backslash is at `start`, and return it with the offset after it.
fn scan_escape(bytes: &[u8], start: usize) -> (UnicodeEscape, usize) {
    let (high, end) = scan_code_unit(bytes, start + 1);
    let Some(high) = high else {
        return (UnicodeEscape::Malformed, end);
    };
    if let Some(ch) = char::from_u32(high) {
        return (UnicodeEscape::CodePoint(ch), end);
    }
    if (0xD800..=0xDBFF).contains(&high)
        && let Some((low @ 0xDC00..=0xDFFF, pair_end)) = unicode_escape(bytes, end)
        && let Some(ch) = char::from_u32(((high - 0xD800) << 10) + (low - 0xDC00) + 0x1_0000)
    {
        return (UnicodeEscape::CodePoint(ch), pair_end);
    }
    (UnicodeEscape::LoneSurrogate, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cooked(source: &str) -> String {
        translate(source).cooked.into_owned()
    }

    #[test]
    fn source_without_backslash_is_borrowed_identity() {
        let t = translate("class A {}");
        assert!(matches!(t.cooked, Cow::Borrowed(_)));
        assert_eq!(t.map.len(), 0);
        assert_eq!(t.map_offset(4), 4);
    }

    #[test]
    fn backslashes_without_eligible_escape_stay_borrowed() {
        // A string with a real `\n` escape has a backslash but nothing to
        // translate, so it must still borrow.
        let t = translate(r#""a\nb""#);
        assert!(matches!(t.cooked, Cow::Borrowed(_)));
    }

    #[test]
    fn translates_escape_in_keyword() {
        assert_eq!(cooked(r"cl\u0061ss A {}"), "class A {}");
    }

    #[test]
    fn multiple_u_letters_are_allowed() {
        assert_eq!(cooked(r"\uuuu0061"), "a");
    }

    #[test]
    fn escaped_backslash_keeps_unicode_text_raw() {
        // `\\` is an even backslash run, so the second backslash is not
        // eligible and `u2126` stays literal (JLS §3.3).
        assert_eq!(cooked(r#""\\u2126""#), r#""\\u2126""#);
    }

    #[test]
    fn translation_is_not_recursive() {
        // `\u005c` decodes to a backslash, which must not start a new escape.
        assert_eq!(cooked(r"\u005cu005a"), r"\u005a");
    }

    #[test]
    fn odd_backslash_run_still_translates() {
        // Three backslashes: the first two stay raw, the third is eligible.
        assert_eq!(cooked(r"\\\u0061"), r"\\a");
    }

    #[test]
    fn escaped_slashes_become_a_comment_prefix() {
        assert_eq!(cooked(r"\u002f\u002f x"), "// x");
    }

    #[test]
    fn newline_escape_translates_to_a_real_line_terminator() {
        assert_eq!(cooked(r"a\u000ab"), "a\nb");
    }

    #[test]
    fn surrogate_escape_is_left_raw() {
        // A Rust String cannot hold an unpaired surrogate, so keep the spelling.
        for source in [r"\uD83D", r"\uDE00", r"\uD83D\uD83D", r"\uDE00\uD83D", r"\uD83D-DE00"] {
            assert_eq!(cooked(source), source);
        }
    }

    #[test]
    fn escapes_left_raw_stay_between_translated_ones() {
        assert_eq!(cooked(r"\u0061 \uD83D \u0062 \uXY \u0063"), r"a \uD83D b \uXY c");
    }

    #[test]
    fn surrogate_pair_escapes_translate_to_a_supplementary_scalar() {
        let translated = translate(r"\uD835\uDC82x");
        assert_eq!(translated.cooked, "𝒂x");
        assert_eq!(translated.map_offset(0), 0);
        assert_eq!(translated.map_offset(4), 12);
        assert_eq!(translated.map_offset(5), 13);
    }

    #[test]
    fn malformed_escape_is_left_raw_and_diagnosed() {
        let t = translate(r"\uXY");
        assert_eq!(t.cooked, r"\uXY");
        assert_eq!(t.errors.len(), 1);
        assert!(t.errors[0].message.contains("Unicode escape"));
    }

    #[test]
    fn offsets_map_back_through_a_translated_escape() {
        // `cl\u0061ss` -> cooked `class` (5 bytes) over 10 original bytes.
        let t = translate(r"cl\u0061ss");
        assert_eq!(t.map_offset(0), 0); // before the escape: identity
        assert_eq!(t.map_offset(2), 2); // start of the decoded 'a'
        assert_eq!(t.map_offset(3), 8); // after the escape
        assert_eq!(t.map_offset(5), 10); // end of `ss`
    }

    #[test]
    fn offsets_map_across_multiple_escapes() {
        // `\u0061\u0062` -> cooked `ab` (2 bytes) over 12 original bytes.
        let t = translate(r"\u0061\u0062");
        assert_eq!(t.map_offset(0), 0);
        assert_eq!(t.map_offset(1), 6);
        assert_eq!(t.map_offset(2), 12);
    }

    #[test]
    fn escape_ends_follow_each_translated_character() {
        let source = r"a\u0062 \uD835\uDC82\u005cu0063 \\u0064 \uD83D";
        assert_eq!(translate(source).escape_ends().collect::<Vec<_>>(), [2, 7, 8]);
    }

    #[test]
    fn ordered_span_mapping_matches_random_access_across_multiple_anchors() {
        let translated = translate(r"a\u0062cd\u0065fg");
        assert_eq!(translated.cooked, "abcdefg");

        // The middle spans cross the first and second translation anchors.
        let mut spans = [Span::new(0, 1), Span::new(1, 3), Span::new(3, 6), Span::new(6, 7)];
        let expected = spans.map(|span| translated.map_span(span));

        translated.map_spans_in_order(spans.iter_mut());

        assert_eq!(spans, expected);
    }
}
