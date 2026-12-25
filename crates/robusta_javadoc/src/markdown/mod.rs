use std::{borrow::Cow, iter, ops::Range, sync::LazyLock};

use robusta_commonmark_java::{
    Arena,
    ext::gfm::tables::TablesExtension,
    node::{Node, NodeData, SourceSpan},
    parser::{IncludeSourceSpans, Parser},
};

use crate::{Tag, TagForm, parser::javadoc_tag::description_start};

/// The parser javadoc reads Markdown comments with.
static PARSER: LazyLock<Parser> = LazyLock::new(|| {
    Parser::builder()
        .extensions([&TablesExtension::create() as _])
        .include_source_spans(IncludeSourceSpans::BlocksAndInlines)
        .build()
});

/// An inline tag or an escape, whose text is not Markdown.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Replaced {
    pub range: Range<usize>,
    /// Whether javadoc renders it as a block.
    pub is_block: bool,
}

impl Replaced {
    /// The inline tags in `tags` and the `escapes`, in order.
    pub(crate) fn all(tags: &[Tag], escapes: Vec<Range<usize>>) -> Vec<Self> {
        let mut replaced = tags
            .iter()
            .filter(|tag| tag.form() == TagForm::Inline)
            .map(|tag| Self { range: tag.range(), is_block: tag.is_block() })
            .chain(escapes.into_iter().map(|range| Self { range, is_block: false }))
            .collect::<Vec<_>>();
        replaced.sort_by_key(|item| item.range.start);
        replaced
    }

    /// The items in `section`, relative to it.
    pub(crate) fn within(items: &[Self], section: &Range<usize>) -> Vec<Self> {
        items
            .iter()
            .filter(|item| section.contains(&item.range.start))
            .map(|Self { range, is_block }| Self {
                // An unclosed tag holds the empty lines after the section.
                range: range.start - section.start..range.end.min(section.end) - section.start,
                is_block: *is_block,
            })
            .collect()
    }
}

/// `content` with each of `items`, which are in order, as one word or HTML comment of its length.
///
/// javadoc replaces the tags before it reads the Markdown, so the text of a tag starts, ends, or
/// joins nothing around it. It puts a tag that is a block on a line of its own.
pub fn replace_tags<'a>(content: &'a str, items: &[Replaced]) -> Cow<'a, str> {
    let mut replaced = String::new();
    let mut cursor = 0;
    for Replaced { range, is_block } in items {
        // A tag can hold others.
        if range.start < cursor {
            continue;
        }
        replaced.push_str(&content[cursor..range.start]);
        let newline = if replaced.is_empty() || replaced.ends_with('\n') { "" } else { "\n" };
        match range.len().checked_sub(newline.len() + "<!---->".len()) {
            Some(width) if *is_block => {
                replaced.extend([newline, "<!--", &"$".repeat(width), "-->"]);
            }
            _ => replaced.extend(iter::repeat_n('$', range.len())),
        }
        cursor = range.end;
    }
    if cursor == 0 {
        return Cow::Borrowed(content);
    }
    replaced.push_str(&content[cursor..]);
    Cow::Owned(replaced)
}

/// The nodes javadoc reads from the Markdown `content`, with their positions in it.
pub struct Tree<'a> {
    content: &'a str,
    line_starts: Vec<usize>,
    root: &'a Node<'a>,
}

impl<'a> Tree<'a> {
    pub fn parse(arena: &'a Arena<'a>, content: &'a str) -> Self {
        let line_starts = iter::once(0)
            .chain(content.match_indices('\n').map(|(newline, _)| newline + 1))
            .collect();
        Self { content, line_starts, root: PARSER.parse(arena, content) }
    }

    pub fn content(&self) -> &'a str {
        self.content
    }

    pub fn root(&self) -> &'a Node<'a> {
        self.root
    }

    /// The byte range of `node`, or `None` for a node without a position, such as a line break.
    ///
    /// commonmark-java also gives a definition the lines after it that start as its title would, up
    /// to the next block. A paragraph there has no position, a setext heading only that of its
    /// underline, and a table's rows have that of the line after them.
    ///
    /// A block starts at its indentation, except fenced code, which starts at its fence. It ends
    /// with its last line, without the line ending or the blank lines after a container's text.
    pub fn span(&self, node: &Node<'_>) -> Option<Range<usize>> {
        let spans = node.get_source_spans();
        let first = *spans.first()?;
        let line = first.get_line_index();
        let start = self.line_starts[line] + first.get_column_index();
        let end = match node.data() {
            NodeData::FencedCodeBlock(code) => {
                let source = &self.content[start..];
                let indent = source.len() - source.trim_start_matches([' ', '\t']).len();
                let closing = usize::from(code.get_closing_fence_length().is_some());
                let end = self.line_end(line + line_count(code.get_literal()) + closing);
                return Some(start + indent..end);
            }
            NodeData::IndentedCodeBlock(code) => {
                self.line_end(line + line_count(code.get_literal()) - 1)
            }
            NodeData::BlockQuote(_)
            | NodeData::BulletList(_)
            | NodeData::OrderedList(_)
            | NodeData::ListItem(_) => {
                let last = spans.iter().rev().find(|span| !self.is_blank(**span));
                let child = node.get_last_child().and_then(|child| self.span(child));
                self.span_end(*last.unwrap_or(&first)).max(child.map_or(0, |child| child.end))
            }
            _ => self.span_end(*spans.last()?),
        };
        Some(start..end)
    }

    /// The lines holding the text of the code block `node`, or `None` when it holds no line.
    pub fn code_text(&self, node: &Node<'_>) -> Option<Range<usize>> {
        let line = node.get_source_spans().first()?.get_line_index();
        let (first, literal) = match node.data() {
            NodeData::FencedCodeBlock(code) => (line + 1, code.get_literal()),
            NodeData::IndentedCodeBlock(code) => (line, code.get_literal()),
            _ => return None,
        };
        let count = line_count(literal);
        (count > 0).then(|| self.line_starts[first]..self.line_end(first + count - 1))
    }

    /// The end of the line at `index`, before its line ending.
    fn line_end(&self, index: usize) -> usize {
        self.line_starts.get(index + 1).map_or(self.content.len(), |next| next - 1)
    }

    /// The end of `span`, a position in its line even where its start is not one.
    fn span_end(&self, span: SourceSpan) -> usize {
        let line = self.line_starts[span.get_line_index()];
        (line + span.get_column_index()).saturating_add_signed(span.get_length())
    }

    /// Whether the line of a container's `span` is blank.
    fn is_blank(&self, span: SourceSpan) -> bool {
        // On a lazy line, which is never blank, a container's span starts at the column of an
        // earlier line, which can be inside a character.
        let start = self.line_starts[span.get_line_index()] + span.get_column_index();
        self.content
            .get(start..self.span_end(span))
            .is_some_and(|text| text.trim_matches([' ', '\t']).is_empty())
    }
}

/// The number of lines in the `literal` of a code block, where each ends with a line ending.
fn line_count(literal: &str) -> usize {
    literal.bytes().filter(|byte| *byte == b'\n').count()
}

/// The children of `node`.
pub fn children<'a>(node: &Node<'a>) -> impl Iterator<Item = &'a Node<'a>> + use<'a> {
    iter::successors(node.get_first_child(), |child| child.get_next())
}

/// The description of the comment and of each block tag in `tags`.
///
/// javadoc reads each as separate Markdown, to the end of its last non-empty line, so a block
/// open there ends with that line, whitespace included.
pub fn sections(content: &str, tags: &[Tag]) -> Vec<Range<usize>> {
    let mut sections = Vec::new();
    let mut start = 0;
    for tag in tags.iter().filter(|tag| tag.form() == TagForm::Block) {
        let line_start = content[..tag.range().start].rfind('\n').map_or(0, |newline| newline + 1);
        sections.push(start.min(line_start)..line_start);
        start = description_start(content, tag);
    }
    sections.push(start..content.len());
    for section in &mut sections {
        section.end = section.start + content[section.clone()].trim_end_matches('\n').len();
    }
    sections
}

/// The quote markers and indentation before `start`, with other characters as spaces.
///
/// A quote marker on a later line takes the space after it, so a marker that `start`'s line
/// follows directly with a list marker or the block gets a space of its own, and the tabs after
/// it become the spaces they spanned.
pub fn continuation_prefix(content: &str, start: usize) -> String {
    let line_start = content[..start].rfind('\n').map_or(0, |newline| newline + 1);
    let line = &content[line_start..start];
    let mut prefix = String::new();
    let mut column = 0;
    let mut shifted = false;
    for (index, ch) in line.char_indices() {
        let next = next_column(column, if ch == '\t' { b'\t' } else { b' ' });
        match ch {
            '>' => {
                prefix.push('>');
                // Indented code right after the marker starts at the space or tab it takes.
                if !content[line_start + index + 1..].starts_with([' ', '\t', '>']) {
                    prefix.push(' ');
                    shifted = true;
                }
            }
            '\t' if shifted => prefix.extend(std::iter::repeat_n(' ', next - column)),
            ch if ch.is_whitespace() => prefix.push(ch),
            _ => prefix.push(' '),
        }
        column = next;
    }
    prefix
}

/// `content` without the indentation all its lines share, which javadoc removes when it
/// reads the comment.
pub fn remove_margin(content: &str) -> String {
    crate::parser::markdown_margin(content.split('\n').collect()).join("\n")
}

/// Skip quote markers while retaining indentation within the innermost quote.
pub fn quote_content(mut line: &str) -> &str {
    loop {
        let Some(rest) = line.trim_start_matches([' ', '\t']).strip_prefix('>') else {
            return line;
        };
        line = rest.strip_prefix(' ').unwrap_or(rest);
    }
}

/// Whether `text` holds only the characters of a table's delimiter row, such as `| :-- |`.
pub fn is_delimiter_row(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, b'|' | b':' | b'-' | b' ' | b'\t'))
}

/// The column after `byte`, with a tab stop every four columns.
pub fn next_column(column: usize, byte: u8) -> usize {
    column + if byte == b'\t' { 4 - column % 4 } else { 1 }
}

/// The column after `text`.
pub fn columns(text: &str) -> usize {
    text.bytes().fold(0, next_column)
}

#[cfg(test)]
mod tests;
