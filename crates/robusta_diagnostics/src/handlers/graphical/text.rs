//! Code-point spellings for invisible characters in diagnostic text.

use std::{borrow::Cow, fmt};

/// Whether a report writes `c` as its code point: a control character, the
/// line or paragraph separator, or a default-ignorable code point.
// https://www.unicode.org/Public/18.0.0/ucd/DerivedCoreProperties.txt
pub(super) fn is_invisible(c: char) -> bool {
    matches!(c,
        '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}'
        // Default_Ignorable_Code_Point
        | '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
        | '\u{ffa0}' | '\u{fff0}'..='\u{fff8}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}'
    )
}

pub(super) fn has_invisible(text: &str) -> bool {
    text.chars().any(is_invisible)
}

/// Columns taken by the code point [`write_visible_char`] writes for `c`.
pub(super) fn code_point_width(c: char) -> usize {
    let digits = u32::from(c).checked_ilog(16).map_or(1, |log| log as usize + 1);
    "<U+>".len() + digits.max(4)
}

/// Escapes every invisible character, for a file name, code, or link.
pub(super) fn escape_invisible(text: &str) -> Cow<'_, str> {
    escape(text, is_invisible)
}

/// Escapes every invisible character but a line feed, which starts a new line
/// of a message, label, help, or note.
pub(super) fn escape_invisible_prose(text: &str) -> Cow<'_, str> {
    escape(text, |c| c != '\n' && is_invisible(c))
}

fn escape(text: &str, escaped: impl Fn(char) -> bool) -> Cow<'_, str> {
    if !text.chars().any(&escaped) {
        return Cow::Borrowed(text);
    }
    let mut visible = String::with_capacity(text.len());
    for c in text.chars() {
        if escaped(c) {
            write_visible_char(&mut visible, c).expect("writing to a String cannot fail");
        } else {
            visible.push(c);
        }
    }
    Cow::Owned(visible)
}

pub(super) fn write_visible_char(f: &mut impl fmt::Write, c: char) -> fmt::Result {
    if is_invisible(c) { write!(f, "<U+{:04X}>", u32::from(c)) } else { f.write_char(c) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_text_is_borrowed() {
        for text in [
            "",
            "plain diagnostic",
            "Café 火 e\u{301}",
            "non-breaking\u{a0}space",
            "emoji 😀",
            "private\u{e000}use, unassigned\u{378}",
        ] {
            assert!(matches!(escape_invisible(text), Cow::Borrowed(_)));
            assert!(matches!(escape_invisible_prose(text), Cow::Borrowed(_)));
        }
    }

    #[test]
    fn invisible_characters_are_code_points() {
        let count = (0..=u32::from(char::MAX))
            .filter_map(char::from_u32)
            .filter(|&c| is_invisible(c))
            .inspect(|&c| {
                let mut visible = String::new();
                write_visible_char(&mut visible, c).unwrap();
                assert_eq!(visible.len(), code_point_width(c), "{visible}");
                assert_eq!(unicode_width::UnicodeWidthStr::width(visible.as_str()), visible.len());
            })
            .count();
        assert_eq!(count, 4241);
        assert_eq!(code_point_width('\0'), 8);
        assert_eq!(code_point_width('\u{e0001}'), 9);
    }

    #[test]
    fn prose_keeps_line_feeds() {
        let text = "a\tline\nb\r\n\u{200b}";
        assert_eq!(escape_invisible_prose(text), "a<U+0009>line\nb<U+000D>\n<U+200B>");
        assert_eq!(escape_invisible(text), "a<U+0009>line<U+000A>b<U+000D><U+000A><U+200B>");
    }
}
