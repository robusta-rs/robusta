use robusta_syntax::{
    identifier::{
        identifier_part, is_horizontal_whitespace, is_horizontal_whitespace_char,
        is_identifier_start,
    },
    line_terminator::split_lines,
    unicode_escape::SourceBytes,
};

use super::JavadocKind;

/// Split the traditional comment `text` after its `/**` into physical lines
/// and strip its `*/` and conventional star margin.
///
/// As in the javadoc tool, a line after the first that has no leading `*`
/// keeps its indentation, so code pasted into `<pre>` without stars keeps its
/// shape.
pub fn traditional_lines(text: &str) -> Vec<&str> {
    split_lines(text)
        .enumerate()
        .map(|(index, line)| {
            strip_traditional_margin(line.strip_suffix("*/").unwrap_or(line), index == 0)
        })
        .collect()
}

/// Whether a Unicode escape in `text`, which starts where one may, spells a line terminator or what
/// can be markup in a comment of `kind`, such as a letter in the name of a tag.
pub fn has_escaped_markup(text: &str, kind: JavadocKind) -> bool {
    let is_markdown = kind == JavadocKind::Markdown;
    // The characters around a Markdown `*` or `_` decide whether it is emphasis.
    if is_markdown && (text.contains("*\\u") || text.contains("_\\u")) {
        return true;
    }
    let translated = robusta_lexer::translate(text);
    translated.escape_ends().any(|end| {
        let (before, after) = translated.cooked.split_at(end);
        match before.chars().next_back().expect("an escape spells a character") {
            // A Markdown backslash escapes the punctuation or line break after it.
            '\\' => is_markdown && after.chars().next().is_none_or(|ch| ch.is_ascii_punctuation()),
            ch if ch.is_ascii_graphic() || ch.is_ascii_whitespace() => true,
            _ => is_markdown && after.starts_with(['*', '_']),
        }
    })
}

/// Drop indentation, leading asterisks, one following space, and trailing
/// spaces and tabs. A star-less line keeps its indentation unless it is the
/// first. A trailing form feed stays, as javadoc does not skip it before the
/// line break that must follow a snippet's colon.
fn strip_traditional_margin(line: &str, first: bool) -> &str {
    let trimmed = line.trim_start_matches(is_horizontal_whitespace_char);
    let body = if trimmed.starts_with('*') {
        let rest = trimmed.trim_start_matches('*');
        rest.strip_prefix(' ').unwrap_or(rest)
    } else if first {
        trimmed
    } else {
        line
    };
    body.trim_end_matches([' ', '\t'])
}

/// How many times `ch`, which is ASCII, starts `text`.
pub fn run_len(text: &str, ch: char) -> usize {
    text.len() - text.trim_start_matches(ch).len()
}

/// The column after `byte`, with a tab stop every four columns.
pub fn next_column(column: usize, byte: u8) -> usize {
    column + if byte == b'\t' { 4 - column % 4 } else { 1 }
}

/// The column after `text`.
pub fn columns(text: &str) -> usize {
    text.bytes().fold(0, next_column)
}

/// Split a Markdown documentation-comment run into physical content lines.
///
/// Each lexer comment contributes one `///` margin. The source slice spanning
/// a run also contains the intervening terminators and indentation, so remove
/// both before exposing the Markdown content. The common leading spaces and
/// tabs after the markers form the run's margin; indentation beyond that and
/// all trailing whitespace are Markdown content and can encode code or a hard
/// line break.
pub fn markdown_lines(text: &str) -> Vec<&str> {
    markdown_margin(split_lines(text).map(strip_markdown_marker).collect())
}

pub fn markdown_literal_lines(text: &str) -> impl Iterator<Item = Option<&str>> {
    source_lines(text).map(|line| {
        let margin = SourceBytes::new(line)
            .take_while(|&(byte, _)| is_horizontal_whitespace(byte))
            .last()
            .map_or(0, |(_, end)| end);
        line[margin..].strip_prefix("///")
    })
}

/// Raw slices split at translated Java line terminators.
fn source_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut bytes = SourceBytes::new(text).peekable();
    let (mut start, mut done) = (0, false);
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        let mut end = start;
        while let Some((byte, next)) = bytes.next() {
            if matches!(byte, b'\r' | b'\n') {
                let line = &text[start..end];
                start = next;
                if byte == b'\r' && bytes.peek().is_some_and(|&(byte, _)| byte == b'\n') {
                    start = bytes.next().expect("peeked LF").1;
                }
                return Some(line);
            }
            end = next;
        }
        done = true;
        Some(&text[start..])
    })
}

pub fn markdown_margin(mut lines: Vec<&str>) -> Vec<&str> {
    let common_margin = lines
        .iter()
        .filter_map(|line| line.bytes().position(|byte| !matches!(byte, b' ' | b'\t')))
        .min()
        .unwrap_or(0);
    for line in &mut lines {
        *line = line.get(common_margin..).unwrap_or("");
    }
    lines
}

fn strip_markdown_marker(line: &str) -> &str {
    let trimmed = line.trim_start_matches(is_horizontal_whitespace_char);
    trimmed.strip_prefix("///").expect("Markdown Javadoc line starts with `///`")
}

/// Whether the `text` after `@see` starts with a reference, not with a quoted string or HTML.
pub fn starts_reference(text: &str) -> bool {
    text.trim_start().starts_with(|ch| ch == '#' || is_identifier_start(ch))
}

/// The length of the reference that starts `text`, whose brackets can hold white space. One that is
/// not closed before a `}` or the next block tag has none.
pub fn reference_len(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut starts_line = false;
    let end = text.bytes().position(|byte| {
        match byte {
            b'(' | b'<' => depth += 1,
            b')' | b'>' => depth -= 1,
            b'}' => return true,
            b'@' if starts_line => return true,
            _ => {}
        }
        let is_whitespace = byte.is_ascii_whitespace();
        starts_line = byte == b'\n' || starts_line && is_whitespace;
        is_whitespace && depth == 0
    });
    (depth == 0).then(|| end.unwrap_or(text.len()))
}

/// The length of `@param <T>` at the start of `text`, indentation included.
/// Its `<T>` names a type parameter, even one spelled like block HTML such as
/// `<PRE>`, and may start a later line.
pub fn type_parameter_tag_len(text: &str) -> Option<usize> {
    let tag = text.trim_start_matches(is_horizontal_whitespace_char);
    let body = tag
        .strip_prefix("@param")?
        .trim_start_matches(|ch| ch == '\n' || is_horizontal_whitespace_char(ch));
    Some(text.len() - body.len() + type_parameter_len(body)?)
}

/// The length of the `<T>` that starts `body`, where `T` is a Java identifier.
pub fn type_parameter_len(body: &str) -> Option<usize> {
    let rest = body.strip_prefix('<')?;
    let name_len = identifier_len(rest);
    (rest.starts_with(is_identifier_start) && rest[name_len..].starts_with('>'))
        .then_some(name_len + 2)
}

/// How many bytes at the start of `text` can be in an identifier.
pub fn identifier_len(text: &str) -> usize {
    text.find(|ch| identifier_part(ch).is_none()).unwrap_or(text.len())
}

pub fn balanced_inline_end(content: &str, position: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (offset, byte) in content.as_bytes()[position..].iter().copied().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(position + offset + 1);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_margin_stars_and_one_space_without_losing_content_indent() {
        assert_eq!(strip_traditional_margin(" * text  ", false), "text");
        assert_eq!(strip_traditional_margin(" ** text  ", false), "text");
        assert_eq!(strip_traditional_margin(" ***   text", false), "  text");
        assert_eq!(strip_traditional_margin(" ** * text", false), "* text");
        assert_eq!(strip_traditional_margin(" ** * text", true), "* text");
        assert_eq!(strip_traditional_margin("*text", false), "text");
        assert_eq!(strip_traditional_margin("   *   spaced", false), "  spaced");
        assert_eq!(strip_traditional_margin("no star", false), "no star");
        assert_eq!(strip_traditional_margin("   *   ", false), "");
        assert_eq!(strip_traditional_margin("\t* tabbed\t", false), "tabbed");
        assert_eq!(strip_traditional_margin(" * {@snippet :\x0c \t", false), "{@snippet :\x0c");
    }

    #[test]
    fn keeps_indentation_of_star_less_lines_after_the_first() {
        assert_eq!(
            traditional_lines("  first\n    code\n        nested\n   "),
            ["first", "    code", "        nested", ""]
        );
    }

    #[test]
    fn strips_each_markdown_margin_without_losing_markdown_whitespace() {
        assert_eq!(
            markdown_lines("/// Summary  \n  ///   indented\r\n\t///"),
            ["Summary  ", "  indented", ""]
        );
    }

    #[test]
    fn literal_markdown_lines_translate_boundaries_and_keep_content_spelling() {
        assert_eq!(
            markdown_margin(
                markdown_literal_lines(r"/// first  \u000d\u000a\u0020/// \u005cu000a")
                    .collect::<Option<Vec<_>>>()
                    .unwrap()
            ),
            vec!["first  ", r"\u005cu000a"]
        );
        assert_eq!(
            markdown_literal_lines("/// first\\u000d\n/// last").collect::<Option<Vec<_>>>(),
            Some(vec![" first", " last"])
        );
        assert!(markdown_literal_lines(r"/// first\u000a\u002f// last").any(|line| line.is_none()));
    }

    #[test]
    fn reference_keeps_spaces_inside_a_member_signature() {
        assert_eq!(
            reference_len("Map#put(Object, Object) label"),
            Some("Map#put(Object, Object)".len())
        );
    }
}
