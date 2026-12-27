//! Java line terminators: LF, CR, and CRLF (JLS §3.4).

/// Whether `byte` starts a line terminator: `\n`, or the `\r` of `\r` /
/// `\r\n`.
#[inline]
pub const fn is_line_terminator(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r')
}

/// Byte length of the line terminator starting at `index`: 2 for `\r\n`,
/// 1 for `\n` or a lone `\r`, and 0 when `index` is not at a terminator.
///
/// `source[index..index + terminator_len(source, index)]` therefore always
/// steps over exactly one logical line break, or stays in place.
#[inline]
pub fn terminator_len(source: &str, index: usize) -> usize {
    match source.as_bytes().get(index) {
        Some(b'\r') if source.as_bytes().get(index + 1) == Some(&b'\n') => 2,
        Some(b'\n' | b'\r') => 1,
        _ => 0,
    }
}

/// Whether `text` contains any line terminator.
#[inline]
pub fn contains_line_terminator(text: &str) -> bool {
    text.bytes().any(is_line_terminator)
}

/// Split `text` into lines on `\n`, `\r`, and `\r\n`, yielding each line
/// without its terminator.
pub fn split_lines(text: &str) -> impl Iterator<Item = &str> {
    split_lines_with_endings(text).map(|line| line.trim_end_matches(['\r', '\n']))
}

/// Split `text` into lines on `\n`, `\r`, and `\r\n`, retaining each line's
/// terminator.
///
/// Empty input and text ending in a terminator yield no empty last line.
pub fn split_lines_with_endings(text: &str) -> SplitLinesWithEndings<'_> {
    SplitLinesWithEndings { text, position: 0 }
}

/// Iterator returned by [`split_lines_with_endings`].
#[derive(Debug, Clone)]
pub struct SplitLinesWithEndings<'text> {
    text: &'text str,
    position: usize,
}

impl<'text> Iterator for SplitLinesWithEndings<'text> {
    type Item = &'text str;

    fn next(&mut self) -> Option<&'text str> {
        if self.position == self.text.len() {
            return None;
        }
        let bytes = self.text.as_bytes();
        let mut end = self.position;
        while end < bytes.len() && !is_line_terminator(bytes[end]) {
            end += 1;
        }
        end += terminator_len(self.text, end);
        let line = &self.text[self.position..end];
        self.position = end;
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminator_len_steps_over_each_spelling_once() {
        assert_eq!(terminator_len("a\nb", 1), 1);
        assert_eq!(terminator_len("a\rb", 1), 1);
        assert_eq!(terminator_len("a\r\nb", 1), 2);
        assert_eq!(terminator_len("ab", 1), 0);
        assert_eq!(terminator_len("a", 1), 0);
    }

    #[test]
    fn split_lines_treats_every_terminator_spelling_as_one_break() {
        let lines: Vec<&str> = split_lines("a\nb\rc\r\nd").collect();
        assert_eq!(lines, ["a", "b", "c", "d"]);
    }

    #[test]
    fn split_lines_with_endings_retains_each_terminator_spelling() {
        let lines: Vec<&str> = split_lines_with_endings("a\nb\rc\r\nd").collect();
        assert_eq!(lines, ["a\n", "b\r", "c\r\n", "d"]);
        assert_eq!(split_lines_with_endings("a\r\n").collect::<Vec<_>>(), ["a\r\n"]);
        assert!(split_lines_with_endings("").next().is_none());
    }

    #[test]
    fn contains_line_terminator_finds_a_lone_carriage_return() {
        assert!(!contains_line_terminator("abc"));
        assert!(contains_line_terminator("a\rc"));
    }
}
