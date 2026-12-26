use std::{borrow::Cow, iter, ops::Range};

use robusta_syntax::identifier::is_horizontal_whitespace_char;

use crate::html::{block_tag_at, preformatted_end};
use crate::parser::{JavadocParts, Tag, TagForm, parse_javadoc, run_len, type_parameter_tag_len};
use crate::{Javadoc, JavadocKind};

/// The content of a comment and the parts of it that are not prose, shared by formatting and
/// linting.
#[derive(Debug)]
pub struct Structure<'a> {
    kind: JavadocKind,
    /// The lines without their margins. In a traditional comment, a block HTML tag or an
    /// `@param <T>` on several lines is joined into one.
    content: Cow<'a, str>,
    parts: JavadocParts,
    verbatim_ranges: Vec<Range<usize>>,
}

impl<'a> Structure<'a> {
    /// Read the `content` of a comment, its lines joined after the margins are removed.
    pub fn new(content: impl Into<Cow<'a, str>>, kind: JavadocKind) -> Self {
        let mut content = content.into();
        let parts = parse_javadoc(&content, kind);
        let verbatim_ranges = match kind {
            JavadocKind::Traditional => verbatim_ranges(&mut content, &parts),
            JavadocKind::Markdown => Vec::new(),
        };
        Self { kind, content, parts, verbatim_ranges }
    }

    pub(super) fn parse(document: Javadoc<'_>) -> Self {
        let mut lines = document.lines();
        if document.kind() == JavadocKind::Traditional {
            if lines.first().is_some_and(|line| line.is_empty()) {
                lines.remove(0);
            }
            if lines.last().is_some_and(|line| line.is_empty()) {
                lines.pop();
            }
        }
        Self::new(lines.join("\n"), document.kind())
    }

    pub fn kind(&self) -> JavadocKind {
        self.kind
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn parts(&self) -> &JavadocParts {
        &self.parts
    }

    /// The tags that javadoc finds.
    pub fn tags(&self) -> &[Tag] {
        &self.parts.tags
    }

    /// The regions of a traditional comment that are kept as written.
    pub fn verbatim_ranges(&self) -> &[Range<usize>] {
        &self.verbatim_ranges
    }

    /// Whether the last tag is an inline tag that nothing closes, which holds everything after it.
    pub fn ends_in_unclosed_tag(&self) -> bool {
        self.tags().last().is_some_and(|tag| !tag.is_closed())
    }

    /// Whether the tags, and the number of escapes, are those of `other`, and no fence hides a tag
    /// that is put after them.
    pub fn has_tags_of(&self, other: &Self) -> bool {
        (other.parts.ends_in_fence || !self.parts.ends_in_fence)
            && self.parts.escapes.len() == other.parts.escapes.len()
            && self.tags().len() == other.tags().len()
            && iter::zip(self.tags(), other.tags())
                .all(|(tag, other)| tag.form() == other.form() && tag.name() == other.name())
    }
}

/// Sort `ranges`, and join those that overlap.
pub fn merge_ranges(ranges: &mut Vec<Range<usize>>) {
    ranges.sort_unstable_by_key(|range| (range.start, range.end));
    let mut write = 0usize;
    for read in 0..ranges.len() {
        if write > 0 && ranges[read].start < ranges[write - 1].end {
            ranges[write - 1].end = ranges[write - 1].end.max(ranges[read].end);
        } else {
            ranges[write] = ranges[read].clone();
            write += 1;
        }
    }
    ranges.truncate(write);
}

/// Whether `text`, at the start of a line, starts with `@@` or `@*`, which stand for `@` and `*`.
///
/// See <https://docs.oracle.com/en/java/javase/25/docs/specs/javadoc/doc-comment-spec.html#escape-sequences>.
pub fn starts_with_escape(text: &str) -> bool {
    text.starts_with("@@") || text.starts_with("@*")
}

/// The regions of a traditional comment that are kept as written: `<pre>` and `<table>` elements,
/// fences, HTML comments, whole HTML tags, and the literals among the tags. No element or fence
/// starts or ends in an attribute value.
fn verbatim_ranges(content: &mut Cow<'_, str>, parts: &JavadocParts) -> Vec<Range<usize>> {
    let mut literals = [&parts.html_comments[..], &parts.whole_html_tags].concat();
    literals.extend(parts.tags.iter().filter(|tag| tag.is_literal()).map(Tag::range));
    merge_ranges(&mut literals);
    let mut literals = literals.into_iter().peekable();
    let mut block_tags = parts
        .tags
        .iter()
        .filter(|tag| tag.form() == TagForm::Block)
        .map(|tag| tag.range().start)
        .peekable();
    let mut values = parts.attribute_values.iter().peekable();
    let mut ranges = Vec::new();
    let mut position = 0usize;
    while position < content.len() {
        if let Some(literal) = literals.next_if(|literal| literal.start <= position) {
            position = position.max(literal.end);
            ranges.push(literal);
            continue;
        }
        if let Some(value) = values.next_if(|value| value.start <= position) {
            position = position.max(value.end);
            continue;
        }
        if let Some(start) = block_tags.next_if(|start| *start <= position) {
            if start == position
                && let Some(len) = type_parameter_tag_len(&content[start..])
            {
                position += len;
                join_lines(content, start..position);
            }
            continue;
        }
        let is_html = content.as_bytes()[position] == b'<';
        // Block HTML can expose a fence at the start of an output flow.
        let fence_start = if is_html {
            block_tag_at(content, position).map(|(_, end)| {
                join_lines(content, position..end);
                let rest = &content[end..];
                content.len() - rest.trim_start_matches(is_horizontal_whitespace_char).len()
            })
        } else {
            line_start(content, position).then_some(position)
        };
        let range = fence_start
            .and_then(|start| fenced_block_range(content, start))
            .or_else(|| Some(position..preformatted_end(content, position, position)?));
        if let Some(mut range) = range {
            // A literal or an attribute value hides a closing tag or fence in it.
            while let Some(hiding) = literals
                .next_if(|literal| literal.start < range.end)
                .or_else(|| values.next_if(|value| value.start < range.end).cloned())
            {
                if hiding.end > range.end {
                    range.end =
                        preformatted_end(content, position, hiding.end).unwrap_or(hiding.end);
                }
            }
            position = range.end;
            ranges.push(range);
            continue;
        }
        let from = position + usize::from(is_html);
        let rest = &content.as_bytes()[from..];
        let next = rest
            .iter()
            .position(|byte| matches!(byte, b'<' | b'\n'))
            .map_or(content.len(), |offset| from + offset + usize::from(rest[offset] == b'\n'));
        let literal = literals.peek().map(|literal| literal.start);
        let value = values.peek().map(|value| value.start);
        position = literal
            .into_iter()
            .chain(value)
            .chain(block_tags.peek().copied())
            .fold(next, usize::min);
    }
    ranges
}

fn line_start(content: &str, position: usize) -> bool {
    position == 0 || content.as_bytes().get(position.wrapping_sub(1)) == Some(&b'\n')
}

/// Join the lines of `range` before line-based flow construction, keeping
/// every offset.
fn join_lines(content: &mut Cow<'_, str>, range: Range<usize>) {
    let mut cursor = range.start;
    while let Some(offset) = content[cursor..range.end].find('\n') {
        let newline = cursor + offset;
        content.to_mut().replace_range(newline..=newline, " ");
        cursor = newline + 1;
    }
}

/// The marker of the fence that starts `text`, and its length.
pub fn opening_fence(text: &str) -> Option<(char, usize)> {
    let marker = text.chars().next().filter(|ch| matches!(ch, '`' | '~'))?;
    let length = run_len(text, marker);
    (length >= 3).then_some((marker, length))
}

fn fenced_block_range(content: &str, line_start: usize) -> Option<Range<usize>> {
    let opening_end =
        content[line_start..].find('\n').map_or(content.len(), |offset| line_start + offset);
    let opening =
        content[line_start..opening_end].trim_start_matches(is_horizontal_whitespace_char);
    let (marker, marker_len) = opening_fence(opening)?;

    let mut next_start = opening_end.checked_add(1)?;
    while next_start <= content.len() {
        let next_end =
            content[next_start..].find('\n').map_or(content.len(), |offset| next_start + offset);
        let candidate = content[next_start..next_end].trim_matches(is_horizontal_whitespace_char);
        let run = run_len(candidate, marker);
        if run >= marker_len && candidate[run..].is_empty() {
            return Some(line_start..next_end);
        }
        if next_end == content.len() {
            break;
        }
        next_start = next_end + 1;
    }
    Some(line_start..content.len())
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

    /// The verbatim ranges of a traditional comment, and its content with the joined lines.
    fn verbatim(content: &str) -> (Cow<'_, str>, Vec<Range<usize>>) {
        let Structure { content, verbatim_ranges, .. } =
            Structure::new(content, JavadocKind::Traditional);
        (content, verbatim_ranges)
    }

    /// The names of the block tags of a traditional comment that are outside its verbatim ranges.
    fn block_tags(content: &str) -> Vec<String> {
        let structure = Structure::new(content, JavadocKind::Traditional);
        let is_outside =
            |start| !structure.verbatim_ranges().iter().any(|range| range.contains(&start));
        structure
            .tags()
            .iter()
            .filter(|tag| tag.form() == TagForm::Block && is_outside(tag.range().start))
            .map(|tag| tag.name().to_string())
            .collect()
    }

    #[test]
    fn detects_nested_inline_literal_and_case_insensitive_pre() {
        let content = "before {@code Map<{A}, B>} after\n<PRE>  x { y }  </Pre> end";
        let (_, ranges) = verbatim(content);

        assert_eq!(
            ranges.iter().map(|range| &content[range.clone()]).collect::<Vec<_>>(),
            ["{@code Map<{A}, B>}", "<PRE>  x { y }  </Pre>"]
        );
    }

    #[test]
    fn keeps_a_fenced_block_together() {
        let content = "before\n```java\n  call(  x );\n```\nafter";
        let (_, ranges) = verbatim(content);

        assert_eq!(
            ranges.iter().map(|range| &content[range.clone()]).collect::<Vec<_>>(),
            ["```java\n  call(  x );\n```"]
        );
    }

    #[test]
    fn html_prefixed_fences_keep_block_tags_inside_the_literal() {
        for marker in ["```", "~~~"] {
            for tag in ["<p>", "<p class=\"note\">", "<li>", "<h2>", "<blockquote>"] {
                for prefix in ["Before.\n", "Before. "] {
                    let literal = format!("{marker}other\n  @return literal\n{marker}");
                    let content = format!("{prefix}{tag}{literal}\n@param value data");
                    let (_, ranges) = verbatim(&content);
                    assert_eq!(
                        ranges.iter().map(|range| &content[range.clone()]).collect::<Vec<_>>(),
                        [&literal]
                    );
                    assert_eq!(block_tags(&content), ["param"]);
                }
            }
        }
    }

    #[test]
    fn html_prefixed_fences_require_complete_attributes() {
        for marker in ["```", "~~~"] {
            for tag in ["<p x,", "<p class=\"note\" =", "<blockquote \"x\""] {
                let content = format!("Before. {tag}\nprose>{marker}other\n@return a tag");
                let (_, ranges) = verbatim(&content);
                assert!(ranges.is_empty(), "{content}");
                assert_eq!(block_tags(&content), ["return"]);
            }
        }
    }

    #[test]
    fn multiline_html_separators_leave_literal_bytes_unchanged() {
        let literal = "```other\n  @return literal\n<p class=\"literal\"\n>\n```";
        let original = format!("Before. <p class=\"note\"\n>{literal}\n@param value data");
        let (content, ranges) = verbatim(&original);
        assert_eq!(content.len(), original.len());
        assert!(content.starts_with("Before. <p class=\"note\" >"));
        assert_eq!(&content[ranges[0].clone()], literal);
        assert_eq!(block_tags(&original), ["param"]);

        for literal in [
            "{@code <p class=\"literal\"\n>}",
            "<pre><p class=\"literal\"\n></pre>",
            "<table><p class=\"literal\"\n></table>",
        ] {
            let (content, ranges) = verbatim(literal);
            assert!(matches!(content, Cow::Borrowed(_)));
            assert_eq!(&content[ranges[0].clone()], literal);
        }
    }

    #[test]
    fn preserves_an_unclosed_tag_to_the_comment_end() {
        for (content, expected) in [
            ("before {@literal unclosed\n  still literal", "{@literal unclosed\n  still literal"),
            ("before {@link List\n  still\n@see Map", "{@link List\n  still\n@see Map"),
            ("<pre>{@code {</pre>\n  still\n@see Map", "<pre>{@code {</pre>\n  still\n@see Map"),
        ] {
            let (_, ranges) = verbatim(content);

            assert_eq!(
                ranges.into_iter().map(|range| &content[range]).collect::<Vec<_>>(),
                [expected]
            );
            assert_eq!(block_tags(content), [""; 0]);
        }
    }
}
