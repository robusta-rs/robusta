use std::{borrow::Cow, iter, ops::Range};

use robusta_commonmark_java::{
    Arena,
    node::{Node, NodeData},
};
use robusta_syntax::identifier::{identifier_name, is_horizontal_whitespace_char};

use crate::html::{
    HtmlBlock, block_tag_at, ends_with_block_element_tag, find_block_tag, opens_element,
    preformatted_end, starts_preformatted, starts_with_block_element,
    starts_with_block_element_tag,
};
use crate::markdown::{Replaced, Tree, children, is_delimiter_row, replace_tags, sections};
use crate::parser::javadoc_tag::{Tag, TagForm, tag_name_character, type_parameter_tag_len};
use crate::parser::{JavadocParts, parse_javadoc, run_len};
use crate::{Javadoc, JavadocKind};

/// Whether a flow contains leading prose or a block tag and its continuation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlowKind {
    Prose,
    BlockTag,
}

/// Atoms separated by breakable spaces; spaces inside an atom stay intact.
///
/// An atom after the first starts with `@` only where it has to start a line: where it is an escape,
/// or the `@deprecated` of an inline tag, which can deprecate the declaration there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Flow {
    kind: FlowKind,
    document_kind: JavadocKind,
    atoms: Vec<String>,
    /// Indices of the atoms that began a source line, after the first.
    line_starts: Vec<usize>,
    opens_tag: bool,
    ends_in_list_or_code: bool,
    html_start: Option<HtmlBlock>,
    html_end: Option<HtmlBlock>,
    starts_in_inline_tag: bool,
    starts_verbatim: bool,
    ends_verbatim: bool,
    pending_space: bool,
    pending_line: bool,
}

impl Flow {
    fn new(kind: FlowKind, document_kind: JavadocKind) -> Self {
        Self {
            kind,
            document_kind,
            atoms: Vec::new(),
            line_starts: Vec::new(),
            opens_tag: false,
            ends_in_list_or_code: false,
            html_start: None,
            html_end: None,
            starts_in_inline_tag: false,
            starts_verbatim: false,
            ends_verbatim: false,
            pending_space: false,
            pending_line: false,
        }
    }

    pub fn kind(&self) -> FlowKind {
        self.kind
    }

    pub fn atoms(&self) -> &[String] {
        &self.atoms
    }

    pub fn atoms_mut(&mut self) -> &mut [String] {
        &mut self.atoms
    }

    pub fn into_atoms(self) -> Vec<String> {
        self.atoms
    }

    /// Indices of the atoms that began a source line, after the first.
    pub fn line_starts(&self) -> &[usize] {
        &self.line_starts
    }

    /// The name of the block tag this flow opens, such as `param`.
    pub fn tag_name(&self) -> Option<&str> {
        let atom = self.atoms.first().filter(|_| self.opens_tag)?;
        atom[1..].split(|ch: char| ch.is_whitespace() || matches!(ch, '{' | '<')).next()
    }

    /// Whether the description of the Markdown block tag this flow opens ends in a list or a
    /// code block.
    pub fn ends_in_list_or_code(&self) -> bool {
        self.ends_in_list_or_code
    }

    /// The block-level HTML tag that starts this flow.
    pub fn html_start(&self) -> Option<HtmlBlock> {
        self.html_start
    }

    /// The block-level HTML tag that ends this flow.
    pub fn html_end(&self) -> Option<HtmlBlock> {
        self.html_end
    }

    /// Whether the first atom is only the block-level HTML tag that starts this
    /// flow. A tag shares its atom with a word on its line that starts with `@`.
    pub fn starts_with_bare_tag(&self) -> bool {
        self.html_start.is_some()
            && self
                .atoms
                .first()
                .is_some_and(|atom| block_tag_at(atom, 0).is_some_and(|(_, end)| end == atom.len()))
    }

    /// The block-level HTML tag that is the only content of this flow.
    pub fn bare_start_tag(&self) -> Option<HtmlBlock> {
        self.html_start.filter(|_| self.atoms.len() == 1 && self.starts_with_bare_tag())
    }

    /// Whether the text of this paragraph, after any `<p>`, starts with the
    /// tag of a block-level HTML element.
    pub fn starts_with_block_element(&self) -> bool {
        let after_paragraph_tag = self.html_start == Some(HtmlBlock::Paragraph);
        self.atoms
            .get(usize::from(after_paragraph_tag && self.starts_with_bare_tag()))
            .is_some_and(|atom| starts_with_block_element(atom, after_paragraph_tag))
    }

    /// Whether this flow of a traditional comment continues an inline tag, which block HTML or a
    /// blank line splits.
    pub fn starts_in_inline_tag(&self) -> bool {
        self.starts_in_inline_tag
    }

    /// Whether the first atom begins with code or literal text.
    pub fn starts_verbatim(&self) -> bool {
        self.starts_verbatim
    }

    /// Whether the last atom ends with code or literal text.
    pub fn ends_verbatim(&self) -> bool {
        self.ends_verbatim
    }

    /// Whether the next text touches an `@deprecated` that starts a line.
    fn ends_with_deprecated(&self) -> bool {
        !self.pending_space && self.atoms.last().is_some_and(|atom| atom == "@deprecated")
    }

    fn append_normal(&mut self, text: &str) {
        self.append_words(text, false);
    }

    fn append_words(&mut self, text: &str, verbatim: bool) {
        let mut start = 0usize;
        for (index, ch) in text.char_indices() {
            if is_horizontal_whitespace_char(ch) {
                self.append_fragment(&text[start..index], verbatim);
                self.pending_space = true;
                start = index + ch.len_utf8();
            }
        }
        self.append_fragment(&text[start..], verbatim);
    }

    fn append_verbatim(&mut self, text: &str) {
        self.append_fragment(text, true);
    }

    fn append_fragment(&mut self, text: &str, verbatim: bool) {
        if text.is_empty() {
            return;
        }
        let after_start_tag = self.bare_start_tag().is_some();
        if self.atoms.is_empty() {
            self.starts_verbatim = verbatim;
            self.atoms.push(text.to_string());
        } else if (self.pending_line && has_to_start_line(text))
            || ((self.pending_space || after_start_tag)
                && !is_line_start_hazard(text, self.document_kind)
                && !ends_with_inline_tag_name(self.atoms.last().expect("non-empty atom list")))
        {
            if self.pending_line {
                self.line_starts.push(self.atoms.len());
            }
            self.atoms.push(text.to_string());
        } else {
            let previous = self.atoms.last_mut().expect("non-empty atom list");
            if self.pending_space {
                previous.push(' ');
            }
            previous.push_str(text);
        }
        self.ends_verbatim = verbatim;
        self.html_end = None;
        self.pending_space = false;
        self.pending_line = false;
    }
}

/// Keep an inline tag's name, such as `{@link`, with the reference after it.
fn ends_with_inline_tag_name(atom: &str) -> bool {
    atom.rfind("{@").is_some_and(|start| {
        let name = &atom[start + 2..];
        !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphabetic())
    })
}

/// Keep prose from becoming a tag, a Markdown block, or a table's delimiter row after
/// wrapping. Prefix checks deliberately include ambiguous markers rather than risk changing
/// meaning.
fn is_line_start_hazard(text: &str, kind: JavadocKind) -> bool {
    if text.starts_with('@') {
        return true;
    }
    if kind != JavadocKind::Markdown {
        return false;
    }
    text.starts_with(['#', '-', '+', '*', '>', '`', '~', '_', '=', '<'])
        || is_delimiter_row(text)
        || text.strip_suffix(['.', ')']).is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// A blank line or a flow of structured Javadoc content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Block {
    Blank,
    Flow(Flow),
    /// One physical line whose spacing and line boundary must survive formatting.
    PreservedLine(String),
}

/// Parsed Javadoc content shared by formatting and linting.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Structure {
    blocks: Vec<Block>,
    tags: Vec<Tag>,
    replaced: Vec<Replaced>,
    literals: Vec<Range<usize>>,
    ends_in_fence: bool,
    has_unclosed_html_comment: bool,
    has_ignorable_names: bool,
}

impl Structure {
    pub(super) fn parse(document: Javadoc<'_>) -> Self {
        let (content, has_interior_line) = normalized_content(document);
        if document.kind() == JavadocKind::Markdown {
            return Self::from_markdown(&content);
        }
        Self::traditional(&content, has_interior_line)
    }

    /// Parse traditional comment content after its margins have been removed.
    pub fn from_traditional(content: &str) -> Self {
        Self::traditional(content, !content.is_empty())
    }

    fn traditional(content: &str, has_interior_line: bool) -> Self {
        let parts = parse_javadoc(content, JavadocKind::Traditional);
        let mut content = Cow::Borrowed(content);
        let ranges = verbatim_ranges(&mut content, &parts);
        let mut tag_starts = parts
            .tags
            .iter()
            .filter(|tag| tag.form() == TagForm::Block)
            .map(|tag| tag.range().start)
            .filter(|start| !ranges.iter().any(|range| range.contains(start)))
            // A tag after an HTML comment or tag on its line stays there, as written.
            .filter(|&start| {
                let before = content[..start].trim_end_matches(is_horizontal_whitespace_char);
                line_start(&content, before.len())
            })
            .peekable();
        let (wrapped, multiline_ranges): (Vec<_>, Vec<_>) = ranges
            .iter()
            .filter(|range| content[(*range).clone()].contains('\n'))
            .cloned()
            .partition(|range| {
                parts.tags.iter().any(|tag| tag.range() == *range && !tag.is_block())
                    && wraps(&content, range)
            });
        let literals = Literals { content: &content, ranges: &ranges, wrapped: &wrapped };
        let mut builder = Builder::new(JavadocKind::Traditional, &parts);
        let mut line_start = 0usize;

        if has_interior_line {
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
                    } else if has_to_start_line(
                        line.trim_start_matches(is_horizontal_whitespace_char),
                    ) {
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
        }
        builder.flush();

        Self {
            blocks: builder.blocks,
            tags: parts.tags,
            replaced: Vec::new(),
            literals: ranges,
            ends_in_fence: false,
            has_unclosed_html_comment: parts.has_unclosed_html_comment,
            has_ignorable_names: matches!(identifier_name(&content), Cow::Owned(_)),
        }
    }

    /// Parse the content of a Markdown comment, its lines joined after the
    /// `///` margins are removed.
    pub fn from_markdown(content: &str) -> Self {
        let JavadocParts { tags, escapes, code, ends_in_fence, .. } =
            parse_javadoc(content, JavadocKind::Markdown);
        let replaced = Replaced::all(&tags, escapes);
        let mut literals = Vec::new();
        let sections = sections(content, &tags)
            .into_iter()
            .map(|section| {
                let mut markdown = parse_section(content, &section, &replaced);
                let start = literals.len();
                literals.append(&mut markdown.literal_ranges(&section, &tags));
                markdown.ranges.reflowable.retain(|paragraph| {
                    let paragraph = paragraph.start + section.start..paragraph.end + section.start;
                    // The spacing in a `<pre>` is text, and a fence that javadoc finds has to stay
                    // at the start of its line.
                    !code.iter().any(|code| intersects(code, paragraph.clone()))
                        && !literals[start..].iter().any(|range| {
                            range.contains(&paragraph.start)
                                && opens_element(&content[range.start..], "pre")
                        })
                });
                (section, markdown)
            })
            .collect();
        Self {
            blocks: markdown_blocks(content, &tags, sections),
            tags,
            replaced,
            literals,
            ends_in_fence,
            has_unclosed_html_comment: false,
            has_ignorable_names: matches!(identifier_name(content), Cow::Owned(_)),
        }
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    pub fn into_blocks(self) -> Vec<Block> {
        self.blocks
    }

    /// The tags that javadoc finds.
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// Whether the last tag is an inline tag that nothing closes, which holds everything after it.
    pub fn ends_in_unclosed_tag(&self) -> bool {
        self.tags.last().is_some_and(|tag| !tag.is_closed())
    }

    /// Whether the comment has a `<!--` after every `-->`, which would hold everything up to one put
    /// after it.
    pub fn has_unclosed_html_comment(&self) -> bool {
        self.has_unclosed_html_comment
    }

    /// What javadoc replaces in `section` of a Markdown comment before it parses the Markdown,
    /// relative to it.
    pub fn replaced_in(&self, section: &Range<usize>) -> Vec<Replaced> {
        Replaced::within(&self.replaced, section)
    }

    /// Whether the tags, and the number of escapes, are those of `other`, and no fence hides a tag
    /// that is put after them.
    pub fn has_tags_of(&self, other: &Self) -> bool {
        (other.ends_in_fence || !self.ends_in_fence)
            && self.replaced.len() == other.replaced.len()
            && self.tags.len() == other.tags.len()
            && iter::zip(&self.tags, &other.tags)
                .all(|(tag, other)| tag.form() == other.form() && tag.name() == other.name())
    }

    /// Code and literal regions of the comment content, which stay whole.
    pub fn literal_ranges(&self) -> &[Range<usize>] {
        &self.literals
    }

    /// Whether the document mentions `name` as a tag subject or a whole name in
    /// structured content. The content fallback deliberately remains
    /// conservative: keeping an import is safer than deleting one referenced
    /// only in prose.
    pub fn mentions(&self, name: &str) -> bool {
        let name = identifier_name(name);
        let contains = |text: &str| {
            let text =
                if self.has_ignorable_names { identifier_name(text) } else { Cow::Borrowed(text) };
            contains_name(&text, &name)
        };
        self.tags.iter().filter_map(Tag::referenced_name).any(contains)
            || self.blocks.iter().any(|block| match block {
                Block::Blank => false,
                Block::Flow(flow) => flow.atoms.iter().any(|atom| contains(atom)),
                Block::PreservedLine(line) => contains(line),
            })
    }
}

pub fn literal_regions(document: Javadoc<'_>) -> Vec<String> {
    let (content, _) = normalized_content(document);
    let structure = match document.kind() {
        JavadocKind::Traditional => Structure::from_traditional(&content),
        JavadocKind::Markdown => Structure::from_markdown(&content),
    };
    structure.literals.into_iter().map(|range| content[range].to_string()).collect()
}

fn normalized_content(document: Javadoc<'_>) -> (String, bool) {
    let mut lines = document.lines();
    if document.kind() == JavadocKind::Traditional {
        if lines.first().is_some_and(|line| line.is_empty()) {
            lines.remove(0);
        }
        if lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
    }
    let has_interior_line = !lines.is_empty();
    (lines.join("\n"), has_interior_line)
}

/// Build Markdown blocks from the reflowable and preserved source ranges.
///
/// The blocks of each of the `sections` come from its own parse. A section ends with its last
/// non-empty line, so the empty lines after it are outside every block.
fn markdown_blocks(
    content: &str,
    tags: &[Tag],
    sections: Vec<(Range<usize>, MarkdownParse)>,
) -> Vec<Block> {
    let tag_starts =
        tags.iter().filter(|tag| tag.form() == TagForm::Block).map(|tag| tag.range().start);
    let sections = iter::zip(iter::once(0).chain(tag_starts), sections)
        .map(|(tag_start, (section, markdown))| {
            // Whitespace after the last text is text only in code.
            let text = content[section.clone()]
                .trim_end_matches(|ch| ch == '\n' || is_horizontal_whitespace_char(ch));
            let text_end = section.start + text.len();
            (tag_start, section, text_end, markdown)
        })
        .collect::<Vec<_>>();

    let parts = JavadocParts::default();
    let mut builder = Builder::new(JavadocKind::Markdown, &parts);
    let mut index = 0;
    let mut section_end = None;
    let mut line_start = 0usize;
    for line in content.split('\n') {
        let line_end = line_start + line.len();
        while sections.get(index + 1).is_some_and(|(next, ..)| *next <= line_end) {
            index += 1;
            trim_trailing_whitespace(&mut builder.blocks, section_end.take());
        }
        let (tag_start, section, text_end, markdown) = &sections[index];
        if index > 0 && line_start <= *tag_start {
            builder.begin_markdown_tag(markdown);
        }
        let blank = line.trim_matches(is_horizontal_whitespace_char).is_empty();
        let (start, end) =
            (line_start.saturating_sub(section.start), line_end.saturating_sub(section.start));
        // What a block tag names can be on lines of its own, before the description.
        let names = line_start < section.start;
        let only_names = names && line_end <= section.start;
        if only_names && blank || !only_names && line_start > section.end {
            builder.blank();
        } else if only_names || range_contains_line(&markdown.ranges.reflowable, start, end) {
            section_end = None;
            builder.append_normal(line);
            builder.physical_space();
        } else if names && !content[line_start..section.start].trim().is_empty() {
            // The line opens the tag's flow even where the description keeps its lines as written.
            builder.append_verbatim(line.trim_start_matches(is_horizontal_whitespace_char));
            builder.flush();
            section_end = Some(builder.blocks.len() - 1);
        } else if blank && !range_contains_line(&markdown.ranges.preserved, start, end)
            || line_start > *text_end && !range_contains_line(&markdown.code, start, end)
        {
            builder.blank();
        } else {
            builder.flush();
            section_end = (!markdown.holds_code(end)).then_some(builder.blocks.len());
            builder.blocks.push(Block::PreservedLine(line.to_string()));
        }
        line_start = line_end.saturating_add(1);
    }
    builder.flush();
    trim_trailing_whitespace(&mut builder.blocks, section_end);
    builder.blocks
}

/// Drop the trailing spaces and tabs of the preserved line, or the verbatim block tag line, at
/// `index`.
fn trim_trailing_whitespace(blocks: &mut [Block], index: Option<usize>) {
    let line = match index.map(|index| &mut blocks[index]) {
        Some(Block::PreservedLine(line)) => line,
        Some(Block::Flow(flow)) => flow.atoms.last_mut().expect("a block tag line"),
        Some(Block::Blank) | None => return,
    };
    line.truncate(line.trim_end_matches([' ', '\t']).len());
}

/// Whether the last line of Markdown `content` is code, so that its trailing
/// whitespace is code text.
pub fn ends_in_code(content: &str) -> bool {
    let JavadocParts { tags, escapes, .. } = parse_javadoc(content, JavadocKind::Markdown);
    let sections = sections(content, &tags);
    let section = sections.last().expect("a comment has a description");
    parse_section(content, section, &Replaced::all(&tags, escapes))
        .holds_code(content.len() - section.start)
}

#[derive(Default)]
struct MarkdownRanges {
    reflowable: Vec<Range<usize>>,
    preserved: Vec<Range<usize>>,
}

#[derive(Default)]
struct MarkdownParse {
    ranges: MarkdownRanges,
    /// The code spans and code blocks.
    code: Vec<Range<usize>>,
    /// The lines holding each code block's text.
    code_text: Vec<Range<usize>>,
    /// The `<pre>` and `<table>` elements.
    elements: Vec<Range<usize>>,
    ends_in_list_or_code: bool,
}

impl MarkdownParse {
    /// Whether the line ending at `line_end` holds code text.
    fn holds_code(&self, line_end: usize) -> bool {
        self.code_text.iter().any(|range| range.start <= line_end && line_end <= range.end)
    }

    /// The ranges in `content` of the code, elements and literal tags in `section`.
    fn literal_ranges(&self, section: &Range<usize>, tags: &[Tag]) -> Vec<Range<usize>> {
        let mut ranges = [&self.code[..], &self.elements]
            .concat()
            .into_iter()
            .map(|range| range.start + section.start..range.end + section.start)
            .chain(
                tags.iter()
                    .filter(|tag| tag.is_literal() && section.contains(&tag.range().start))
                    .map(Tag::range),
            )
            .collect();
        merge_ranges(&mut ranges);
        ranges
    }
}

/// Parse a `section` of `content` as Markdown, with the tags and escapes in it `replaced`.
fn parse_section(content: &str, section: &Range<usize>, replaced: &[Replaced]) -> MarkdownParse {
    let content = &content[section.clone()];
    let replaced = replace_tags(content, &Replaced::within(replaced, section));
    let arena = Arena::new();
    let tree = Tree::parse(&arena, &replaced);
    let mut markdown = MarkdownParse {
        ends_in_list_or_code: tree.root().get_last_child().is_some_and(|last| {
            last.as_list_block().is_some()
                || last.as_fenced_code_block().is_some()
                || last.as_indented_code_block().is_some()
        }),
        ..MarkdownParse::default()
    };
    for node in children(tree.root()) {
        collect_code(&tree, node, &mut markdown);
        // Text whose lines the definition before it holds is preserved with it, as a new line
        // break could make its start the definition's title.
        let Some(range) = tree.span(node) else { continue };
        if let Some(reflow_start) = markdown_reflow_start(node, &content[range.clone()]) {
            let reflow_start = range.start + reflow_start;
            if reflow_start > range.start {
                markdown.ranges.preserved.push(range.start..reflow_start);
            }
            if reflow_start < range.end {
                markdown.ranges.reflowable.push(reflow_start..range.end);
            }
        } else {
            markdown.ranges.preserved.push(range);
        }
    }
    markdown.elements = preformatted_elements(&replaced, &markdown.code);
    markdown
}

/// The `<pre>` and `<table>` elements of `section`, which start outside `code`.
fn preformatted_elements(section: &str, code: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut elements = Vec::new();
    let mut position = 0;
    while let Some(offset) = section[position..].find('<') {
        let start = position + offset;
        position = if let Some(range) = code.iter().find(|range| range.contains(&start)) {
            range.end
        } else if let Some(end) = preformatted_end(section, start, start) {
            elements.push(start..end);
            end
        } else {
            start + 1
        };
    }
    elements
}

/// Where the top-level Markdown `node` with the text `source` starts to reflow, dropping the
/// indentation of its lines, or `None` when every line keeps its spacing.
///
/// A line after the first that could be a delimiter row keeps the paragraph as written, as it
/// makes a table where the text before it fills one line.
pub fn markdown_reflow_start(node: &Node<'_>, source: &str) -> Option<usize> {
    (node.as_paragraph().is_some()
        && children(node)
            .all(|child| matches!(child.data(), NodeData::Text(_) | NodeData::SoftLineBreak(_)))
        && !source.contains("{@")
        && !source.split('\n').skip(1).any(is_delimiter_row))
    .then(|| indented_marker_prefix_len(source))
}

fn indented_marker_prefix_len(source: &str) -> usize {
    if !source.starts_with(is_horizontal_whitespace_char)
        || source.split_ascii_whitespace().next().is_none_or(|word| {
            word.starts_with('@') || !is_line_start_hazard(word, JavadocKind::Markdown)
        })
    {
        return 0;
    }
    // Preserve the literal marker and its paragraph.
    source.len()
}

fn collect_code(tree: &Tree<'_>, node: &Node<'_>, markdown: &mut MarkdownParse) {
    if matches!(
        node.data(),
        NodeData::Code(_) | NodeData::FencedCodeBlock(_) | NodeData::IndentedCodeBlock(_)
    ) {
        markdown.code.extend(tree.span(node));
        markdown.code_text.extend(tree.code_text(node));
    }
    for child in children(node) {
        collect_code(tree, child, markdown);
    }
}

fn range_contains_line(ranges: &[Range<usize>], line_start: usize, line_end: usize) -> bool {
    ranges.iter().any(|range| {
        if line_start == line_end {
            range.start <= line_start && line_start < range.end
        } else {
            range.start <= line_start && line_end <= range.end
        }
    })
}

fn merge_ranges(ranges: &mut Vec<Range<usize>>) {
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

struct Builder<'a> {
    blocks: Vec<Block>,
    current: Option<Flow>,
    active_kind: FlowKind,
    document_kind: JavadocKind,
    /// The parts of a traditional comment.
    parts: &'a JavadocParts,
    /// Where the next text of a traditional comment is in its content.
    position: usize,
}

impl<'a> Builder<'a> {
    fn new(document_kind: JavadocKind, parts: &'a JavadocParts) -> Self {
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

    fn begin_tag(&mut self) {
        self.flush();
        self.active_kind = FlowKind::BlockTag;
        let mut flow = Flow::new(FlowKind::BlockTag, self.document_kind);
        flow.opens_tag = true;
        self.current = Some(flow);
    }

    /// Open the block tag whose section of a Markdown comment parses to `markdown`.
    fn begin_markdown_tag(&mut self, markdown: &MarkdownParse) {
        self.begin_tag();
        self.ensure_flow().ends_in_list_or_code = markdown.ends_in_list_or_code;
    }

    fn ensure_flow(&mut self) -> &mut Flow {
        if self.current.is_none() {
            self.current = Some(self.new_flow());
        }
        self.current.as_mut().expect("a flow was just opened")
    }

    fn append_normal(&mut self, text: &str) {
        let mut rest = text;
        while self.document_kind == JavadocKind::Traditional
            && let Some((block, start, end)) =
                find_block_tag(rest, |start| self.parts.is_attribute_value(self.position + start))
        {
            self.append_prose(&rest[..start]);
            self.position += start;
            if block.starts_flow() {
                self.begin_html(block);
            }
            self.ensure_flow().append_fragment(&rest[start..end], false);
            if block.ends_flow() {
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

    fn append_verbatim(&mut self, text: &str) {
        self.ensure_flow().append_verbatim(text);
    }

    fn physical_space(&mut self) {
        if let Some(flow) = &mut self.current {
            flow.pending_space = true;
            flow.pending_line = true;
        }
    }

    fn blank(&mut self) {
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

    fn flush(&mut self) {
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

/// Whether `text`, at the start of a line, starts with `@@` or `@*`, which stand for `@` and `*`.
///
/// See <https://docs.oracle.com/en/java/javase/25/docs/specs/javadoc/doc-comment-spec.html#escape-sequences>.
pub fn starts_with_escape(text: &str) -> bool {
    text.starts_with("@@") || text.starts_with("@*")
}

/// Whether `text`, at the start of a line, has to stay there: an escape, or `@deprecated`, which
/// can deprecate the declaration also in an inline tag, with any block HTML that touches it.
pub fn has_to_start_line(text: &str) -> bool {
    starts_with_escape(text)
        || text.strip_prefix("@deprecated").is_some_and(|rest| {
            rest.is_empty()
                || rest.starts_with(is_horizontal_whitespace_char)
                || block_tag_at(rest, 0).is_some()
                || starts_preformatted(rest)
        })
}

fn intersects(left: &Range<usize>, right: Range<usize>) -> bool {
    // An unclosed literal includes its final empty line at EOF.
    left.start < right.end
        && (right.start < left.end || (right.is_empty() && right.start == left.end))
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
fn opening_fence(text: &str) -> Option<(char, usize)> {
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

pub fn contains_name(haystack: &str, name: &str) -> bool {
    !name.is_empty()
        && haystack.match_indices(name).any(|(start, matched)| {
            let before = haystack[..start].chars().next_back();
            let after = haystack[start + matched.len()..].chars().next();
            before.is_none_or(|character| !identifier_character(character))
                && after.is_none_or(|character| !identifier_character(character))
        })
}

fn identifier_character(character: char) -> bool {
    character.is_alphanumeric()
        || character == '_'
        || character == '$'
        || (!character.is_ascii()
            && !character.is_whitespace()
            && !character.is_ascii_punctuation())
}

#[cfg(test)]
mod tests {
    use robusta_ast::CommentKind;

    use crate::parser::tests::comment;

    use super::*;

    fn structure(source: &str) -> Structure {
        Javadoc::from_comment(source, &comment(source, CommentKind::MultiLineBlock))
            .expect("test source is Javadoc")
            .structure()
    }

    fn markdown_structure(source: &str) -> Structure {
        Javadoc::from_comment(source, &comment(source, CommentKind::Line))
            .expect("test source is Markdown Javadoc")
            .structure()
    }

    /// The verbatim ranges of a traditional comment, and its content with the joined lines.
    fn verbatim(content: &str) -> (Cow<'_, str>, Vec<Range<usize>>) {
        let parts = parse_javadoc(content, JavadocKind::Traditional);
        let mut content = Cow::Borrowed(content);
        let ranges = verbatim_ranges(&mut content, &parts);
        (content, ranges)
    }

    /// The names of the block tags that open a flow of a traditional comment.
    fn flow_tags(content: &str) -> Vec<String> {
        let structure = Structure::from_traditional(content);
        let flows = structure.blocks().iter().filter_map(|block| match block {
            Block::Flow(flow) => flow.tag_name(),
            Block::Blank | Block::PreservedLine(_) => None,
        });
        flows.map(str::to_string).collect()
    }

    #[test]
    fn prose_keeps_non_breaking_spaces_inside_atoms() {
        for kind in [JavadocKind::Traditional, JavadocKind::Markdown] {
            let mut flow = Flow::new(FlowKind::Prose, kind);
            flow.append_normal("a\u{a0}b c");
            assert_eq!(flow.atoms(), ["a\u{a0}b", "c"]);
        }
    }

    #[test]
    fn prose_breaks_only_on_java_horizontal_whitespace() {
        for space in [
            '\u{b}', '\u{85}', '\u{a0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}',
            '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}',
            '\u{200a}', '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}',
        ] {
            let atom = format!("{space}a{space}b{space}");
            let mut flow = Flow::new(FlowKind::Prose, JavadocKind::Traditional);
            flow.append_normal(&format!(" \t\u{c}{atom}\t\u{c} c "));
            assert_eq!(flow.atoms(), [atom, "c".to_string()]);
        }
    }

    #[test]
    fn paragraph_boundaries_preserve_unicode_spaces() {
        let structure = structure("/**\n * Before.\u{3000}<p>\u{a0}@support\u{202f}\n */");
        let atoms = structure
            .blocks()
            .iter()
            .map(|block| match block {
                Block::Flow(flow) => flow.atoms(),
                _ => panic!("expected prose flows"),
            })
            .collect::<Vec<_>>();

        assert_eq!(atoms, [&["Before.\u{3000}"][..], &["<p>", "\u{a0}@support\u{202f}"]]);
    }

    #[test]
    fn splits_prose_from_each_block_tag() {
        let structure = structure(
            "/**\n * Summary text.\n *\n * @param value first value\n * continued\n * @return result\n */",
        );

        assert_eq!(
            structure
                .blocks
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
        let structure = structure(
            "/**\n * {@code first} line\n * second {@link Map#get(Object) the\n * getter}\n * @param value text\n * ends {@code x}\n */",
        );
        let [Block::Flow(prose), Block::Flow(tag)] = structure.blocks() else {
            panic!("expected a prose flow and a tag flow: {:?}", structure.blocks());
        };

        assert_eq!(
            prose.atoms(),
            ["{@code first}", "line", "second", "{@link Map#get(Object)", "the", "getter}"]
        );
        assert_eq!(prose.line_starts(), [2, 5]);
        assert_eq!(prose.tag_name(), None);
        assert!(prose.starts_verbatim());
        assert!(!prose.ends_verbatim());
        assert_eq!(tag.tag_name(), Some("param"));
        assert_eq!(tag.line_starts(), [3]);
        assert!(tag.ends_verbatim());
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
                    assert_eq!(flow_tags(&content), ["param"]);
                    let markdown = Structure::from_markdown(&content);
                    assert!(
                        markdown.literal_ranges().iter().all(|range| range.start > ranges[0].start)
                    );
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
                assert_eq!(flow_tags(&content), ["return"]);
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
        assert_eq!(flow_tags(&original), ["param"]);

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
            assert_eq!(flow_tags(content), [""; 0]);
        }
    }

    #[test]
    fn name_boundaries_conservatively_include_unicode_identifier_parts() {
        assert!(!contains_name("A\u{301}", "A"));
        assert!(!contains_name("$List", "List"));
        assert!(contains_name("See List.", "List"));
    }

    #[test]
    fn markdown_reflows_only_plain_paragraphs() {
        let plain =
            markdown_structure("/// Élégant plain words on one line.\n/// More plain words.");
        assert!(matches!(plain.blocks.as_slice(), [Block::Flow(_)]));

        for source in [
            "/// # Heading",
            "/// - a list item\n/// lazy continuation without indentation",
            "/// | first | second |\n/// | --- | --- |\n/// | a | b |",
            "/// Cells a|b\n/// :-",
            "/// A [link](https://example.com) in prose.",
            "/// An `inline code span` in prose.",
            "/// a hard break\\\n/// continues here",
            "/// > a block quote\n/// lazy continuation",
        ] {
            let structure = markdown_structure(source);
            assert!(
                structure.blocks.iter().all(|block| matches!(block, Block::PreservedLine(_))),
                "Markdown structure was made reflowable: {source:?}"
            );
        }
    }

    #[test]
    fn tags_and_literals_record_where_they_are() {
        let content = "See {@link List} and {@code x}.\n  @param value `{@link Map}`";
        let structure = Structure::from_markdown(content);
        let text = |range: Range<usize>| &content[range];

        assert_eq!(
            structure.tags().iter().map(|tag| text(tag.range())).collect::<Vec<_>>(),
            ["{@link List}", "{@code x}", "@param"]
        );
        assert_eq!(
            structure.literal_ranges().iter().cloned().map(text).collect::<Vec<_>>(),
            ["{@code x}", "`{@link Map}`"]
        );
    }

    #[test]
    fn markdown_table_elements_hold_inline_tags() {
        let content = "<table>\n<tr><td>\n\n{@link List} `{@link Map}`\n\n</td></tr>\n</table>";
        let structure = Structure::from_markdown(content);
        let text = |range: Range<usize>| &content[range];

        assert_eq!(
            structure.tags().iter().map(|tag| text(tag.range())).collect::<Vec<_>>(),
            ["{@link List}"]
        );
        assert_eq!(
            structure.literal_ranges().iter().cloned().map(text).collect::<Vec<_>>(),
            [content]
        );
    }

    #[test]
    fn markdown_sections_end_with_trailing_whitespace_only_in_code() {
        let preserved = |content| {
            Structure::from_markdown(content)
                .blocks
                .into_iter()
                .filter_map(|block| match block {
                    Block::PreservedLine(line) => Some(line),
                    Block::Blank | Block::Flow(_) => None,
                })
                .collect::<Vec<_>>()
        };

        assert_eq!(preserved("a\n\n    code  "), ["    code  "]);
        assert_eq!(preserved("- a\n\n      code\t"), ["- a", "", "      code\t"]);
        assert_eq!(preserved("> ```\n> b  "), ["> ```", "> b  "]);
        assert_eq!(preserved("```\nb  \n```  "), ["```", "b  ", "```"]);
        assert_eq!(preserved("a\n\n    code\n      "), ["    code"]);
        assert_eq!(preserved("# h  \n@param x y\n\n    code  "), ["# h", "    code  "]);
        assert_eq!(preserved("- a  \n\n\n\n@param x y"), ["- a"]);
        assert_eq!(preserved("1. ```\n   b\n\n\n@param x y"), ["1. ```", "   b"]);
        assert!(!ends_in_code("```\nb\n```"));
        assert!(ends_in_code("a\n\n    code"));
    }

    #[test]
    fn markdown_raw_html_keeps_the_complete_document_physical() {
        let structure = markdown_structure(
            "/// <script>\n/// call(  one );\n///\n/// call(  two );\n/// </script>",
        );

        assert!(structure.blocks.iter().all(|block| matches!(block, Block::PreservedLine(_))));
    }

    #[test]
    fn markdown_plain_block_tags_keep_their_javadoc_flow_kind() {
        let structure = markdown_structure(
            "/// Summary.\n/// @param value plain description\n/// @return plain result",
        );

        assert_eq!(
            structure
                .blocks
                .iter()
                .map(|block| match block {
                    Block::Flow(flow) => flow.kind(),
                    Block::Blank | Block::PreservedLine(_) => {
                        panic!("plain Markdown Javadoc should remain reflowable")
                    }
                })
                .collect::<Vec<_>>(),
            [FlowKind::Prose, FlowKind::BlockTag, FlowKind::BlockTag]
        );
    }
}
