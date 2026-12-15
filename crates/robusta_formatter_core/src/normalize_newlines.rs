// Adapted from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/crates/oxc_formatter_core/src/normalize_newlines.rs

//! Normalizing `\r` and `\r\n` to `\n`, the only line break the IR supports.
//! The printer turns them into the configured line ending when it prints.
//!
//! These are Java's line terminators besides `\n` itself (JLS §3.4). The
//! Unicode separators U+2028 / U+2029 are ordinary characters in Java source,
//! so they stay as written.

use robusta_allocator::{Allocator, StringBuilder as ArenaStringBuilder};

/// Replace `\r\n` and `\r` with `\n`, since it's the only line break type supported by the printer.
/// The normalized text is built in `allocator`'s arena.
///
/// Returns `text` itself if it contains no `\r`, without copying it.
pub fn normalize_newlines_in<'a>(text: &'a str, allocator: &'a Allocator) -> &'a str {
    let bytes = text.as_bytes();
    let mut result = None;
    let mut last_end = 0;
    while let Some(offset) = memchr::memchr(b'\r', &bytes[last_end..]) {
        let start = last_end + offset;
        // Create the string builder at the first match. Result is never longer than `text`.
        let result = result
            .get_or_insert_with(|| ArenaStringBuilder::with_capacity_in(text.len(), allocator));
        result.push_str(&text[last_end..start]);
        result.push_str("\n");
        // `\r\n` is one line break
        last_end = if bytes.get(start + 1) == Some(&b'\n') { start + 2 } else { start + 1 };
    }

    // `text` itself if nothing matched
    let Some(mut result) = result else {
        return text;
    };
    result.push_str(&text[last_end..]);
    result.into_str()
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use cow_utils::CowUtils;

    use super::*;

    #[test]
    fn normalize_newlines_edge_cases() {
        let texts = [
            "",
            "a",
            "a\nb",
            "\r",
            "\r\n",
            "\n\r",
            "\r\r",
            "\r\r\n",
            "\r\n\r\n",
            "a\rb\r\nc\nd",
            "a\r",
            "\ra",
            "あ\r\nい\rう",
            "\u{2028}\r\u{2029}",
            "\u{2028}\n",
            "a\u{2029}\r\nb",
        ];
        for text in texts {
            let crlf = text.cow_replace("\r\n", "\n");
            let expected = crlf.cow_replace('\r', "\n");

            let allocator = Allocator::default();
            assert_eq!(normalize_newlines_in(text, &allocator), expected, "{text:?}");
        }
        // LS / PS are not line breaks for the IR, and the text itself is returned, not a copy
        let text = "a\u{2028}b\u{2029}c";
        let allocator = Allocator::default();
        assert!(ptr::eq(normalize_newlines_in(text, &allocator), text));
    }
}
