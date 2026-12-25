// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/src/lexer/identifier.rs
use robusta_syntax::identifier::{
    IdentifierPart, identifier_part, is_identifier_ignorable_ascii, is_identifier_part_ascii,
    remove_ignorable_characters,
};

use crate::{
    Lexer, TokenKind,
    keyword::match_keyword,
    offset32,
    search::{SafeByteMatchTable, safe_byte_match_table},
};

static NOT_ASCII_ID_CONTINUE_TABLE: SafeByteMatchTable =
    safe_byte_match_table!(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$')));

impl Lexer<'_> {
    /// Consume an identifier and return its kind.
    /// `CHECK_KEYWORD` may be false only for starting bytes that cannot begin a keyword.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    pub(super) fn identifier_name_handler<const CHECK_KEYWORD: bool>(&mut self) -> TokenKind {
        let start = self.pos;
        // Consume the ASCII letters, digits, `_` and `$` that make up most identifiers.
        // Unicode characters and ignorable ASCII controls take the uncommon path.
        let next_byte = self.byte_search(&NOT_ASCII_ID_CONTINUE_TABLE);
        if next_byte.is_some_and(|byte| !byte.is_ascii() || is_identifier_ignorable_ascii(byte)) {
            return self.identifier_name_uncommon(start);
        }
        self.identifier_kind::<CHECK_KEYWORD>(start)
    }

    /// Token handler for an identifier starting with an ASCII byte.
    ///
    /// Does the same as `identifier_name_handler`, then finishes the token.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    pub(super) fn identifier_token<const CHECK_KEYWORD: bool>(&mut self, start: usize) {
        self.pos = start + 1;
        let next_byte = self.byte_search(&NOT_ASCII_ID_CONTINUE_TABLE);
        if next_byte.is_some_and(|byte| !byte.is_ascii() || is_identifier_ignorable_ascii(byte)) {
            return self.identifier_token_uncommon(start);
        }
        let kind = self.identifier_kind::<CHECK_KEYWORD>(start);
        self.finish_fresh_token(kind, start);
    }

    /// Kind of the identifier or keyword from `start` to the current position.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    fn identifier_kind<const CHECK_KEYWORD: bool>(&self, start: usize) -> TokenKind {
        if CHECK_KEYWORD {
            match_keyword(&self.src[start..self.pos])
        } else {
            TokenKind::Identifier
        }
    }

    /// Finish an identifier which contains a Unicode character or an ignorable character.
    /// The current position must be on that character.
    #[cold]
    #[inline(never)]
    fn identifier_token_uncommon(&mut self, start: usize) {
        let kind = self.identifier_name_uncommon(start);
        self.finish_fresh_token(kind, start);
    }

    /// Consume the rest of an identifier from its first Unicode or ignorable character,
    /// and return its kind.
    #[cold]
    #[inline(never)]
    fn identifier_name_uncommon(&mut self, start: usize) -> TokenKind {
        let mut first_ignorable = None;
        while let Some(&byte) = self.src.get(self.pos) {
            if byte.is_ascii() {
                if !is_identifier_part_ascii(byte) {
                    break;
                }
                if is_identifier_ignorable_ascii(byte) {
                    first_ignorable.get_or_insert(self.pos);
                }
                self.pos += 1;
            } else {
                let ch = self.peek_char().unwrap();
                match identifier_part(ch) {
                    Some(IdentifierPart::Ignorable) => {
                        first_ignorable.get_or_insert(self.pos);
                    }
                    Some(IdentifierPart::Significant) => {}
                    None => break,
                }
                self.pos += ch.len_utf8();
            }
        }
        let Some(first) = first_ignorable else {
            // A character no identifier may contain can end a keyword, as in `class☃`
            return match_keyword(&self.src[start..self.pos]);
        };
        let name = remove_ignorable_characters(&self.text[start..self.pos], first - start);
        // `cl\u200cass` is `class`
        let kind = match_keyword(name.as_bytes());
        if kind.is_identifier() {
            self.identifier_names.insert(offset32(start), name);
        }
        kind
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use robusta_syntax::identifier::identifier_name;

    use crate::{TokenKind, tokenize};

    #[test]
    fn identifier_identity_removes_java_ignorable_characters() {
        for ch in ('\u{0000}'..='\u{0008}')
            .chain('\u{000e}'..='\u{001b}')
            .chain('\u{007f}'..='\u{009f}')
            .chain(['\u{00ad}', '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{feff}'])
        {
            let source = format!("co{ch}un{ch}t{ch}");
            let result = tokenize(&source);
            assert!(result.errors.is_empty(), "{:?}", result.errors);
            assert_eq!(result.identifier_names[&0], "count");
            assert_eq!(result.tokens[0].span.source_text(&source), source);
        }
    }

    #[test]
    fn identifier_ends_do_not_depend_on_search_batches() {
        for len in [1, 15, 16, 17, 40] {
            let prefix: String = "aZ_$9".chars().cycle().take(len).collect();
            for (continuation, cooked) in
                [("", None), ("é1", None), ("\u{1}z", Some("z")), ("\u{200b}z", Some("z"))]
            {
                let identifier = format!("{prefix}{continuation}");
                for delimiter in ["", "(", " x"] {
                    let source = format!("{identifier}{delimiter}");
                    let result = tokenize(&source);
                    assert!(result.errors.is_empty(), "{:?}", result.errors);
                    assert_eq!(result.tokens[0].kind, TokenKind::Identifier, "{source:?}");
                    assert_eq!(result.tokens[0].span.source_text(&source), identifier);
                    let expected = cooked.map(|rest| format!("{prefix}{rest}"));
                    assert_eq!(result.identifier_names.get(&0), expected.as_ref(), "{source:?}");
                }
            }
        }
    }

    #[test]
    fn unchanged_identifier_names_need_no_cooked_storage() {
        for name in [
            "count",
            "_",
            "$value2",
            "Á",
            "A\u{0301}",
            "α",
            "a\u{034f}",
            "a\u{fe0f}",
            "a\u{e0100}",
            "a\u{1d173}",
            "a\u{e0001}",
            // New in Unicode 17, one of each category
            "\u{a7ce}",
            "\u{a7cf}",
            "\u{a7f1}",
            "\u{88f}",
            "\u{16ff4}",
            "\u{20c1}",
            "a\u{1acf}",
            "a\u{11b61}",
            "a\u{11de0}",
        ] {
            let result = tokenize(name);
            assert!(result.errors.is_empty(), "{:?}", result.errors);
            assert!(result.identifier_names.is_empty(), "{name:?}");
            assert!(matches!(identifier_name(name), Cow::Borrowed(value) if value == name));
        }
    }
}
