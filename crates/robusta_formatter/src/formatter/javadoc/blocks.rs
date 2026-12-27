use std::ops::Range;

use robusta_javadoc::{
    HtmlBlock, JavadocKind, JavadocParts, Structure, Tag, TagForm, opening_fence,
    starts_preformatted, tag_name_character, type_parameter_tag_len,
};
use robusta_syntax::identifier::is_horizontal_whitespace_char;

use super::html::{ends_with_block_element_tag, find_block_tag, starts_with_block_element_tag};
use super::wrap::{Flow, FlowKind, has_to_start_line};

/// A blank line or a flow of structured Javadoc content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Block {
    Blank,
    Flow(Flow),
    /// One physical line whose spacing and line boundary must survive formatting.
    PreservedLine(String),
}

/// Split a traditional comment into the blocks that layout places.
pub fn traditional_blocks(structure: &Structure<'_>) -> Vec<Block> {
    let (content, parts, ranges) =
        (structure.content(), structure.parts(), structure.verbatim_ranges());
    let mut tag_starts = parts
        .tags
        .iter()
        .filter(|tag| tag.form() == TagForm::Block)
        .map(|tag| tag.range().start)
        .filter(|start| !ranges.iter().any(|range| range.contains(start)))
        // A tag after an HTML comment or tag on its line stays there, as written.
        .filter(|&start| {
            let before = content[..start].trim_end_matches(is_horizontal_whitespace_char);
            before.is_empty() || before.ends_with('\n')
        })
        .peekable();
    let (wrapped, multiline_ranges): (Vec<_>, Vec<_>) =
        ranges.iter().filter(|range| content[(*range).clone()].contains('\n')).cloned().partition(
            |range| {
                parts.tags.iter().any(|tag| tag.range() == *range && !tag.is_block())
                    && wraps(content, range)
            },
        );
    let literals = Literals { content, ranges, wrapped: &wrapped };
    let mut builder = Builder::new(JavadocKind::Traditional, parts);
    let mut line_start = 0usize;

    for line in content.split('\n') {
        let line_end = line_start + line.len();
        let blank = line.trim_matches(is_horizontal_whitespace_char).is_empty()
            && !ranges.iter().any(|range| intersects(range, line_start..line_end));
        if blank && parts.is_attribute_value(line_start) {
            builder.physical_space();
        } else if blank {
            builder.blank();
        } else {
            let mut segments_start = line_start;
            if let Some(start) = tag_starts.next_if(|start| *start < line_end) {
                builder.begin_tag();
                if let Some(len) = type_parameter_tag_len(&content[start..line_end]) {
                    builder.append_prose(&content[start..start + len]);
                    segments_start = start + len;
                }
            } else if has_to_start_line(line.trim_start_matches(is_horizontal_whitespace_char)) {
                // Another `@` would join the flow before it.
                builder.position = line_start;
                builder.ensure_flow();
            }
            append_line_segments(&mut builder, &literals, segments_start..line_end);

            let verbatim_continues = multiline_ranges
                .iter()
                .any(|range| range.start <= line_end && range.end > line_end);
            if verbatim_continues {
                builder.flush();
            } else {
                builder.physical_space();
            }
        }

        line_start = line_end.saturating_add(1);
    }
    builder.flush();
    builder.blocks
}

/// Collects the blocks of a comment.
pub struct Builder<'a> {
    pub blocks: Vec<Block>,
    current: Option<Flow>,
    active_kind: FlowKind,
    document_kind: JavadocKind,
    /// The parts of a traditional comment.
    parts: &'a JavadocParts,
    /// Where the next text of a traditional comment is in its content.
    position: usize,
}

impl<'a> Builder<'a> {
    pub fn new(document_kind: JavadocKind, parts: &'a JavadocParts) -> Self {
        Self {
            blocks: Vec::new(),
            current: None,
            active_kind: FlowKind::Prose,
            document_kind,
            parts,
            position: 0,
        }
    }

    fn new_flow(&self) -> Flow {
        let mut flow = Flow::new(self.active_kind, self.document_kind);
        flow.starts_in_inline_tag = self
            .parts
            .tags
            .iter()
            .map(Tag::range)
            .any(|tag| tag.start < self.position && self.position < tag.end);
        flow
    }

    pub fn begin_tag(&mut self) {
        self.flush();
        self.active_kind = FlowKind::BlockTag;
        let mut flow = Flow::new(FlowKind::BlockTag, self.document_kind);
        flow.opens_tag = true;
        self.current = Some(flow);
    }

    /// Start a paragraph after `marker`, which holds the block quote markers at the columns `quotes`.
    pub fn begin_quote(&mut self, marker: &str, quotes: Vec<usize>) {
        self.flush();
        let flow = self.ensure_flow();
        flow.quotes = quotes;
        flow.append_verbatim(marker);
    }

    pub fn ensure_flow(&mut self) -> &mut Flow {
        if self.current.is_none() {
            self.current = Some(self.new_flow());
        }
        self.current.as_mut().expect("a flow was just opened")
    }

    pub fn append_normal(&mut self, text: &str) {
        let mut rest = text;
        while self.document_kind == JavadocKind::Traditional
            && let Some((block, start, end)) =
                find_block_tag(rest, |start| self.parts.is_attribute_value(self.position + start))
        {
            self.append_prose(&rest[..start]);
            self.position += start;
            if block != HtmlBlock::HeadingEnd {
                self.begin_html(block);
            }
            self.ensure_flow().append_fragment(&rest[start..end], false);
            if matches!(
                block,
                HtmlBlock::List
                    | HtmlBlock::ListEnd
                    | HtmlBlock::HeadingEnd
                    | HtmlBlock::Blockquote
            ) {
                self.end_html(block);
            }
            self.position += end - start;
            rest = &rest[end..];
        }
        self.append_prose(rest);
    }

    fn begin_html(&mut self, block: HtmlBlock) {
        // `@deprecated<p>` does not deprecate the declaration, but `@deprecated` before a line
        // break does.
        if self.current.as_ref().is_some_and(Flow::ends_with_deprecated) {
            return;
        }
        self.flush();
        let mut flow = self.new_flow();
        flow.html_start = Some(block);
        self.current = Some(flow);
    }

    fn end_html(&mut self, block: HtmlBlock) {
        if let Some(flow) = &mut self.current {
            flow.html_end = Some(block);
        }
        self.flush();
    }

    fn append_prose(&mut self, text: &str) {
        // A split at block HTML or a literal must not expose a new tag.
        // Source block tags already have their own flow from begin_tag(), and an `@` that starts a
        // Markdown line outside a tag is an escape.
        if self.document_kind == JavadocKind::Traditional
            && self.current.is_none()
            && text.trim_start_matches(is_horizontal_whitespace_char).starts_with('@')
            && matches!(self.blocks.last(), Some(Block::Flow(_)))
            && let Some(Block::Flow(mut previous)) = self.blocks.pop()
        {
            previous.pending_space = true;
            self.current = Some(previous);
        }
        self.ensure_flow().append_normal(text);
    }

    pub fn append_verbatim(&mut self, text: &str) {
        self.ensure_flow().append_verbatim(text);
    }

    pub fn physical_space(&mut self) {
        if let Some(flow) = &mut self.current {
            flow.pending_space = true;
            flow.pending_line = true;
        }
    }

    pub fn blank(&mut self) {
        // `<p>` belongs to the paragraph after it.
        if self.bare_start_tag() != Some(HtmlBlock::Paragraph) {
            self.flush();
            self.blocks.push(Block::Blank);
        }
    }

    /// The block HTML tag that is the only content of the current flow.
    fn bare_start_tag(&self) -> Option<HtmlBlock> {
        self.current.as_ref()?.bare_start_tag()
    }

    pub fn flush(&mut self) {
        let Some(flow) = self.current.take() else {
            return;
        };
        if !flow.atoms.is_empty() {
            self.blocks.push(Block::Flow(flow));
        }
    }
}

/// The content of a traditional comment and the regions of it that are not prose.
struct Literals<'a> {
    content: &'a str,
    ranges: &'a [Range<usize>],
    /// The `ranges` of the inline tags on several lines, whose text wraps like the text around them.
    wrapped: &'a [Range<usize>],
}

fn append_line_segments(builder: &mut Builder<'_>, literals: &Literals<'_>, line: Range<usize>) {
    let content = literals.content;
    let mut cursor = line.start;
    for range in literals.ranges.iter().filter(|range| intersects(range, line.clone())) {
        let start = range.start.max(line.start);
        let end = range.end.min(line.end);
        if cursor < start {
            builder.position = cursor;
            builder.append_normal(&content[cursor..start]);
        }
        builder.position = start;
        cursor = end;
        if literals.wrapped.contains(range) {
            builder.ensure_flow().append_words(&content[start..end], true);
            continue;
        }
        // A line break between a literal and the text that touches it would show as a space.
        let touches = |ch: char| !ch.is_ascii_whitespace();
        if range.start < line.start {
            // Keep a tag-like word or a fence after the literal on the same line.
            let rest = content[end..line.end].trim_start_matches(is_horizontal_whitespace_char);
            let is_element =
                starts_preformatted(&content[range.clone()]) && !content[..end].ends_with("-->");
            let shows_space = !is_element
                && content[end..].starts_with(touches)
                && !starts_with_block_element_tag(&content[end..]);
            if shows_space || rest.starts_with('@') || opening_fence(rest).is_some() {
                cursor = line.end;
            }
            builder.flush();
            builder.blocks.push(Block::PreservedLine(content[line.start..cursor].to_string()));
            if cursor == line.end {
                break;
            }
            continue;
        }
        let multiline = content[range.clone()].contains('\n');
        let preformatted = starts_preformatted(&content[range.clone()]);
        if preformatted {
            builder.begin_html(HtmlBlock::Preformatted);
        } else if multiline
            && builder.bare_start_tag().is_none()
            && !content[..start].ends_with(touches)
        {
            builder.flush();
        }
        builder.append_verbatim(&content[start..end]);
        if preformatted && !multiline {
            builder.end_html(HtmlBlock::Preformatted);
        }
    }
    if cursor < line.end {
        builder.position = cursor;
        builder.append_normal(&content[cursor..line.end]);
    }
}

pub fn intersects(left: &Range<usize>, right: Range<usize>) -> bool {
    // An unclosed literal includes its final empty line at EOF.
    left.start < right.end
        && (right.start < left.end || (right.is_empty() && right.start == left.end))
}

/// Whether the text of the inline tag at `range` in `content` means the same on other lines.
fn wraps(content: &str, range: &Range<usize>) -> bool {
    let (before, after) = (&content[..range.start], &content[range.end..]);
    let text = content[range.start + "{@".len()..range.end - "}".len()]
        .trim_start_matches(tag_name_character);
    // Where nothing else separates them, a line break after the name shows as a space between the
    // text before the tag and its own.
    let separates = text.trim_start_matches(is_horizontal_whitespace_char).starts_with('\n')
        && !before.is_empty()
        && !before.ends_with(|ch: char| ch.is_ascii_whitespace())
        && !ends_with_block_element_tag(before);
    // After a `}` that starts a line, javadoc reads an `@` as if it started the line. Wrapping can
    // put any `}` after white space there.
    let starts_line = text.ends_with(|ch: char| ch.is_ascii_whitespace())
        && after.trim_start_matches(is_horizontal_whitespace_char).starts_with('@');
    !separates && !starts_line
}

#[cfg(test)]
mod tests {
    use robusta_javadoc::Javadoc;

    use super::*;

    /// The blocks of the traditional comment that is `source`.
    fn blocks(source: &str) -> Vec<Block> {
        let comments = robusta_lexer::tokenize(source).comments;
        let (document, _) =
            Javadoc::from_comments(source, &comments).expect("test source is Javadoc");
        traditional_blocks(&document.structure())
    }

    #[test]
    fn paragraph_boundaries_preserve_unicode_spaces() {
        let blocks = blocks("/**\n * Before.\u{3000}<p>\u{a0}@support\u{202f}\n */");
        let atoms = blocks
            .iter()
            .map(|block| match block {
                Block::Flow(flow) => &flow.atoms[..],
                _ => panic!("expected prose flows"),
            })
            .collect::<Vec<_>>();

        assert_eq!(atoms, [&["Before.\u{3000}"][..], &["<p>", "\u{a0}@support\u{202f}"]]);
    }

    #[test]
    fn splits_prose_from_each_block_tag() {
        let blocks = blocks(
            "/**\n * Summary text.\n *\n * @param value first value\n * continued\n * @return result\n */",
        );

        assert_eq!(
            blocks
                .iter()
                .map(|block| match block {
                    Block::Blank => None,
                    Block::Flow(flow) => Some(flow.kind),
                    Block::PreservedLine(_) =>
                        unreachable!("traditional Javadoc has no preserved blocks"),
                })
                .collect::<Vec<_>>(),
            [Some(FlowKind::Prose), None, Some(FlowKind::BlockTag), Some(FlowKind::BlockTag)]
        );
    }

    #[test]
    fn flows_record_source_lines_tags_and_verbatim_edges() {
        let blocks = blocks(
            "/**\n * {@code first} line\n * second {@link Map#get(Object) the\n * getter}\n * @param value text\n * ends {@code x}\n */",
        );
        let [Block::Flow(prose), Block::Flow(tag)] = &blocks[..] else {
            panic!("expected a prose flow and a tag flow: {blocks:?}");
        };

        assert_eq!(
            prose.atoms,
            ["{@code first}", "line", "second", "{@link Map#get(Object)", "the", "getter}"]
        );
        assert_eq!(prose.line_starts, [2, 5]);
        assert_eq!(prose.tag_name(), None);
        assert!(prose.starts_verbatim);
        assert!(!prose.ends_verbatim);
        assert_eq!(tag.tag_name(), Some("param"));
        assert_eq!(tag.line_starts, [3]);
        assert!(tag.ends_verbatim);
    }
}
