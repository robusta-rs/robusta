use std::{iter, ops::Range};

use robusta_commonmark_java::{
    Arena,
    node::{Node, NodeData},
};
use robusta_javadoc::{
    Javadoc, JavadocKind, JavadocParts, Structure, Tag, TagForm, columns, merge_ranges,
    opens_element, parse_javadoc, preformatted_end,
};
use robusta_syntax::identifier::is_horizontal_whitespace_char;

use crate::formatter::javadoc::{
    blocks::{Block, Builder, intersects},
    wrap::is_line_start_hazard,
};

use super::tree::{
    Replaced, Tree, children, continuation_prefix, is_delimiter_row, replace_tags, sections,
};

/// Build Markdown blocks from the reflowable and preserved source ranges.
///
/// The blocks of each section come from its own parse. A section ends with its last non-empty
/// line, so the empty lines after it are outside every block.
pub fn markdown_blocks(structure: &Structure<'_>) -> Vec<Block> {
    let (content, tags) = (structure.content(), structure.tags());
    let replaced = Replaced::all(structure.parts());
    let tag_starts =
        tags.iter().filter(|tag| tag.form() == TagForm::Block).map(|tag| tag.range().start);
    let sections = iter::zip(iter::once(0).chain(tag_starts), sections(content, tags))
        .map(|(tag_start, section)| {
            let mut markdown = parse_section(content, &section, &replaced);
            let literals = markdown.literal_ranges(&section, tags);
            let reflows = |paragraph: Range<usize>| {
                // The spacing in a `<pre>` is text, and a fence that javadoc finds has to stay at
                // the start of its line.
                !structure.parts().code.iter().any(|code| intersects(code, paragraph.clone()))
                    && !literals.iter().any(|range| {
                        range.contains(&paragraph.start)
                            && opens_element(&content[range.start..], "pre")
                    })
            };
            markdown.ranges.reflowable.retain(|paragraph| {
                reflows(paragraph.start + section.start..paragraph.end + section.start)
            });
            markdown.quoted.retain(|lines| {
                let start = section.start + lines[0].start;
                let paragraph = start..section.start + lines[lines.len() - 1].end;
                let escapes = &structure.parts().escapes;
                let line_start = content[..start].rfind('\n').map_or(0, |newline| newline + 1);
                // javadoc ends the summary before a line that starts with a quote marker, so the
                // paragraph that opens the comment keeps its lines, as does one on a tag's line.
                // After a marker, an escape that starts a lazy line would be text.
                !content[..line_start].trim().is_empty()
                    && line_start >= section.start
                    && !escapes.iter().any(|escape| intersects(escape, paragraph.clone()))
                    && reflows(paragraph)
            });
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
            builder.begin_tag();
            builder.ensure_flow().ends_in_list_or_code = markdown.ends_in_list_or_code;
        }
        let blank = line.trim_matches(is_horizontal_whitespace_char).is_empty();
        let (start, end) =
            (line_start.saturating_sub(section.start), line_end.saturating_sub(section.start));
        // What a block tag names can be on lines of its own, before the description.
        let names = line_start < section.start;
        let only_names = names && line_end <= section.start;
        let quoted = markdown
            .quoted
            .iter()
            .flat_map(|lines| lines.iter().enumerate())
            .find(|(_, text)| start <= text.start && text.end <= end);
        if only_names && blank || !only_names && line_start > section.end {
            builder.blank();
        } else if let Some((index, text)) = quoted {
            section_end = None;
            let text = section.start + text.start..section.start + text.end;
            if index == 0 {
                let prefix = continuation_prefix(content, text.start);
                let quotes =
                    prefix.match_indices('>').map(|(quote, _)| columns(&prefix[..quote])).collect();
                builder.begin_quote(&content[line_start..text.start], quotes);
            }
            builder.append_normal(&content[text]);
            builder.physical_space();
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

/// Whether the last line of `document` is Markdown code, so that its trailing whitespace is code
/// text.
pub fn ends_in_code(document: Javadoc<'_>) -> bool {
    if document.kind() != JavadocKind::Markdown {
        return false;
    }
    let Some(lines) = document.literal_lines() else { return false };
    let content = lines.join("\n");
    let parts = parse_javadoc(&content, JavadocKind::Markdown);
    let sections = sections(&content, &parts.tags);
    let section = sections.last().expect("a comment has a description");
    parse_section(&content, section, &Replaced::all(&parts))
        .holds_code(content.len() - section.start)
}

#[derive(Default)]
struct MarkdownRanges {
    reflowable: Vec<Range<usize>>,
    preserved: Vec<Range<usize>>,
}

#[derive(Default)]
pub struct MarkdownParse {
    ranges: MarkdownRanges,
    /// The text on each line of the paragraphs directly in a block quote that reflow.
    quoted: Vec<Vec<Range<usize>>>,
    /// The code spans and code blocks.
    code: Vec<Range<usize>>,
    /// The lines holding each code block's text.
    code_text: Vec<Range<usize>>,
    /// The `<pre>` and `<table>` elements.
    elements: Vec<Range<usize>>,
    ends_in_list_or_code: bool,
}

impl MarkdownParse {
    /// Read the `tree` of a section whose text is `source`.
    pub fn new(tree: &Tree<'_>, source: &str) -> Self {
        let mut markdown = Self {
            ends_in_list_or_code: tree.root().get_last_child().is_some_and(|last| {
                last.as_list_block().is_some()
                    || last.as_fenced_code_block().is_some()
                    || last.as_indented_code_block().is_some()
            }),
            ..Self::default()
        };
        for node in children(tree.root()) {
            collect_nested(tree, node, source, &mut markdown);
            // Text whose lines the definition before it holds is preserved with it, as a new line
            // break could make its start the definition's title.
            let Some(range) = tree.span(node) else { continue };
            if let Some(reflow_start) = markdown_reflow_start(node, &source[range.clone()]) {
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
        markdown.elements = preformatted_elements(tree.content(), &markdown.code);
        markdown
    }

    /// Whether the line ending at `line_end` holds code text.
    fn holds_code(&self, line_end: usize) -> bool {
        self.code_text.iter().any(|range| range.start <= line_end && line_end <= range.end)
    }

    /// The ranges in `content` of the code, elements and literal tags in `section`.
    pub fn literal_ranges(&self, section: &Range<usize>, tags: &[Tag]) -> Vec<Range<usize>> {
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
    let source = &content[section.clone()];
    let replaced = replace_tags(source, &Replaced::within(replaced, section));
    let arena = Arena::new();
    MarkdownParse::new(&Tree::parse(&arena, &replaced), source)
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

/// Collect the code and the quoted paragraphs in `node`.
fn collect_nested(tree: &Tree<'_>, node: &Node<'_>, source: &str, markdown: &mut MarkdownParse) {
    if matches!(
        node.data(),
        NodeData::Code(_) | NodeData::FencedCodeBlock(_) | NodeData::IndentedCodeBlock(_)
    ) {
        markdown.code.extend(tree.span(node));
        markdown.code_text.extend(tree.code_text(node));
    }
    for child in children(node) {
        if node.as_block_quote().is_some()
            && let Some(lines) = text_lines(tree, child)
        {
            let text = lines.iter().map(|line| &source[line.clone()]).collect::<Vec<_>>();
            if markdown_reflow_start(child, &text.join("\n")) == Some(0) {
                markdown.quoted.push(lines);
            }
        }
        collect_nested(tree, child, source, markdown);
    }
}

/// The text on each line of `paragraph`, or `None` when something has no position.
///
/// The position of the paragraph itself can hold the marker of a quote around it on a line that
/// leaves out another.
fn text_lines(tree: &Tree<'_>, paragraph: &Node<'_>) -> Option<Vec<Range<usize>>> {
    children(paragraph)
        .collect::<Vec<_>>()
        .split(|child| child.as_soft_line_break().is_some())
        .map(|line| Some(tree.span(line.first()?)?.start..tree.span(line.last()?)?.end))
        .collect()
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

#[cfg(test)]
mod tests {
    use crate::formatter::javadoc::wrap::FlowKind;

    use super::*;

    /// The Markdown comment that is `source`.
    fn document(source: &str) -> Javadoc<'_> {
        let comments = robusta_lexer::tokenize(source).comments;
        Javadoc::from_comments(source, &comments).expect("test source is Markdown Javadoc").0
    }

    fn blocks(source: &str) -> Vec<Block> {
        markdown_blocks(&document(source).structure())
    }

    /// The literal ranges of the Markdown `content`.
    fn literal_ranges(content: &str) -> Vec<Range<usize>> {
        let structure = Structure::new(content, JavadocKind::Markdown);
        let replaced = Replaced::all(structure.parts());
        sections(content, structure.tags())
            .iter()
            .flat_map(|section| {
                parse_section(content, section, &replaced).literal_ranges(section, structure.tags())
            })
            .collect()
    }

    /// The text of the literal ranges of the Markdown `content`.
    fn literals(content: &str) -> Vec<&str> {
        literal_ranges(content).into_iter().map(|range| &content[range]).collect()
    }

    #[test]
    fn markdown_reflows_only_plain_paragraphs() {
        let plain = blocks("/// Élégant plain words on one line.\n/// More plain words.");
        assert!(matches!(plain.as_slice(), [Block::Flow(_)]));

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
            assert!(
                blocks(source).iter().all(|block| matches!(block, Block::PreservedLine(_))),
                "Markdown structure was made reflowable: {source:?}"
            );
        }
    }

    #[test]
    fn tags_and_literals_record_where_they_are() {
        let content = "See {@link List} and {@code x}.\n  @param value `{@link Map}`";
        let structure = Structure::new(content, JavadocKind::Markdown);

        assert_eq!(
            structure.tags().iter().map(|tag| &content[tag.range()]).collect::<Vec<_>>(),
            ["{@link List}", "{@code x}", "@param"]
        );
        assert_eq!(literals(content), ["{@code x}", "`{@link Map}`"]);
    }

    #[test]
    fn code_regions_hold_no_tags_and_start_at_their_fences() {
        assert_eq!(
            literals("Before `{@link List}`.\n```java\ncall(  value );\n```"),
            ["`{@link List}`", "```java\ncall(  value );\n```"]
        );
        for marker in ["```", "~~~"] {
            for tag in ["<p>", "<p class=\"note\">", "<li>", "<h2>", "<blockquote>"] {
                for prefix in ["Before.\n", "Before. "] {
                    let before = format!("{prefix}{tag}");
                    let content = format!(
                        "{before}{marker}other\n  @return literal\n{marker}\n@param value data"
                    );
                    assert!(
                        literal_ranges(&content).iter().all(|range| range.start > before.len())
                    );
                }
            }
        }
    }

    #[test]
    fn markdown_table_elements_hold_inline_tags() {
        let content = "<table>\n<tr><td>\n\n{@link List} `{@link Map}`\n\n</td></tr>\n</table>";
        let structure = Structure::new(content, JavadocKind::Markdown);

        assert_eq!(
            structure.tags().iter().map(|tag| &content[tag.range()]).collect::<Vec<_>>(),
            ["{@link List}"]
        );
        assert_eq!(literals(content), [content]);
    }

    #[test]
    fn markdown_sections_end_with_trailing_whitespace_only_in_code() {
        let preserved = |content| {
            markdown_blocks(&Structure::new(content, JavadocKind::Markdown))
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
        assert!(!ends_in_code(document("/// ```\n/// b\n/// ```")));
        assert!(ends_in_code(document("/// a\n///\n///     code")));
    }

    #[test]
    fn markdown_raw_html_keeps_the_complete_document_physical() {
        let blocks =
            blocks("/// <script>\n/// call(  one );\n///\n/// call(  two );\n/// </script>");

        assert!(blocks.iter().all(|block| matches!(block, Block::PreservedLine(_))));
    }

    #[test]
    fn markdown_plain_block_tags_keep_their_javadoc_flow_kind() {
        let blocks =
            blocks("/// Summary.\n/// @param value plain description\n/// @return plain result");

        assert_eq!(
            blocks
                .iter()
                .map(|block| match block {
                    Block::Flow(flow) => flow.kind,
                    Block::Blank | Block::PreservedLine(_) => {
                        panic!("plain Markdown Javadoc should remain reflowable")
                    }
                })
                .collect::<Vec<_>>(),
            [FlowKind::Prose, FlowKind::BlockTag, FlowKind::BlockTag]
        );
    }
}
