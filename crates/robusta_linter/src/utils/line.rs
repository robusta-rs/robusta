use robusta_span::Span;
use robusta_syntax::line_terminator::is_line_terminator;

/// Byte offset of the first character of the line containing `offset`.
// Spans bound source offsets to `u32`, so positions computed from an in-span
// offset cannot truncate.
#[expect(clippy::cast_possible_truncation)]
pub fn line_start(source: &str, offset: u32) -> u32 {
    source.as_bytes()[..offset as usize]
        .iter()
        .rposition(|&byte| is_line_terminator(byte))
        .map_or(0, |position| position + 1) as u32
}

/// Byte offset where the content of the line containing `offset` ends,
/// excluding the line's terminator.
// Spans bound source offsets to `u32`, so positions computed from an in-span
// offset cannot truncate.
#[expect(clippy::cast_possible_truncation)]
pub fn line_content_end(source: &str, offset: u32) -> u32 {
    source.as_bytes()[offset as usize..]
        .iter()
        .position(|&byte| is_line_terminator(byte))
        .map_or(source.len(), |position| offset as usize + position) as u32
}

/// The line containing `offset`, without its terminator.
pub fn line_span(source: &str, offset: u32) -> Span {
    Span::new(line_start(source, offset), line_content_end(source, offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_span_covers_the_line_without_its_terminator() {
        let source = "one\r\ntwo\rthree";
        assert_eq!(line_span(source, 0), Span::new(0, 3));
        assert_eq!(line_span(source, 6), Span::new(5, 8));
        assert_eq!(line_span(source, 14), Span::new(9, 14));
        assert_eq!(line_span("", 0), Span::new(0, 0));
    }
}
