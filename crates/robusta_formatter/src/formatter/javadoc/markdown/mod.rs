use std::any::Any;
use std::borrow::Cow;
use std::fmt::Write as _;
use std::iter;
use std::ops::Range;

use robusta_commonmark_java::{
    Arena,
    ext::gfm::tables::{Alignment, TableCell},
    node::{Heading, Node, NodeData},
};

use robusta_formatter_core::IndentWidth;
use robusta_javadoc::{JavadocKind, Structure, columns};

use crate::{DescriptionWithDot, JavadocOptions};

use super::normalize::{append_trailing_dot, capitalize_first};

mod blocks;
mod code;
mod lists;
mod tree;

pub use self::blocks::{MarkdownParse, ends_in_code, markdown_blocks};
pub use self::tree::{
    Replaced, Tree, children, continuation_prefix, is_delimiter_row, remove_margin, replace_tags,
    sections,
};
use self::{blocks::markdown_reflow_start, tree::quote_content};

/// The structure of a Markdown comment's `content` after normalization.
pub fn normalized_structure(content: String, options: JavadocOptions) -> Structure<'static> {
    let structure = Structure::new(content, JavadocKind::Markdown);
    normalize(&structure, options).unwrap_or(structure)
}

/// Normalize headings, emphasis, lists, tables, and code blocks, or return
/// `None` when nothing changes or the edits would change where javadoc finds a tag.
fn normalize(structure: &Structure<'_>, options: JavadocOptions) -> Option<Structure<'static>> {
    let content = structure.content();
    let sections = sections(content, structure.tags());
    let replaced = Replaced::all(structure.parts());
    let mut edits = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        if !has_markup(&content[section.clone()]) {
            continue;
        }
        let tags = Replaced::within(&replaced, section);
        // Block tag descriptions keep their case and ending.
        let options = if index == 0 { options } else { JavadocOptions::default() };
        let found = section_edits(&content[section.clone()], tags, options);
        edits.extend(found.into_iter().map(|edit| Edit {
            range: edit.range.start + section.start..edit.range.end + section.start,
            ..edit
        }));
    }
    if edits.is_empty() {
        return None;
    }
    // A code line rewritten under its block's prefix can indent the least-indented line.
    apply(content, &mut edits)
        .map(|normalized| remove_margin(&normalized))
        .filter(|normalized| normalized != content)
        .map(|normalized| Structure::new(normalized, JavadocKind::Markdown))
        .filter(|normalized| normalized.has_tags_of(structure))
}

/// Whether any rule could apply to a section. Plain prose skips the Markdown parser.
fn has_markup(content: &str) -> bool {
    if content.contains(['*', '|']) || content.contains("__") {
        return true;
    }
    let mut block_start = true;
    content.split('\n').any(|line| {
        let quoted = line.trim_start_matches([' ', '\t']).starts_with('>');
        let line = quote_content(line);
        let text = line.trim_start_matches([' ', '\t']);
        // Indented code cannot interrupt a paragraph, but can follow a heading.
        let code = block_start && columns(&line[..line.len() - text.len()]) >= 4;
        let number = text.trim_start_matches(|ch: char| ch.is_ascii_digit());
        let marker = text.starts_with(['-', '+', '=', '`', '~'])
            || (number.len() < text.len() && number.starts_with(['.', ')']));
        block_start = text.is_empty() || text.starts_with('#');
        quoted || code || marker
    })
}

/// The edits for one Markdown `section` with the `tags` and escapes.
fn section_edits(section: &str, mut tags: Vec<Replaced>, options: JavadocOptions) -> Vec<Edit> {
    let mut content = Cow::Borrowed(section);
    loop {
        match pass_edits(&content, &tags, options) {
            Pass::Reparse(mut edits) => {
                let Some(edited) = apply(&content, &mut edits) else { return Vec::new() };
                shift(&mut tags, &edits);
                content = Cow::Owned(edited);
            }
            Pass::Done(edits) if matches!(content, Cow::Borrowed(_)) => return edits,
            Pass::Done(mut edits) => {
                return apply(&content, &mut edits)
                    .map_or_default(|edited| vec![Edit::new(0..section.len(), edited)]);
            }
        }
    }
}

/// What one parse of a section gives.
enum Pass {
    /// The edits to apply first, as the others need the positions after them.
    Reparse(Vec<Edit>),
    Done(Vec<Edit>),
}

fn pass_edits(source: &str, tags: &[Replaced], options: JavadocOptions) -> Pass {
    let arena = Arena::new();
    let replaced = replace_tags(source, tags);
    let content = &*replaced;
    let tree = Tree::parse(&arena, content);
    let mut normalizer = Normalizer {
        tree: &tree,
        content,
        source,
        options,
        edits: Vec::new(),
        lists: Vec::new(),
        margins: Vec::new(),
        wording: Vec::new(),
    };
    normalizer.children(tree.root(), Scope { root: true, ..Scope::default() });
    let Normalizer { mut edits, mut lists, margins, wording, .. } = normalizer;
    // A shorter marker can reach a paragraph after its list, whose indentation the output
    // drops anyway.
    if !lists.is_empty() {
        lists.extend(margins);
    }
    if !lists.is_empty()
        && let Some(edited) = apply(content, &mut lists).filter(|edited| edited != content)
        && same_tree(tree.root(), &edited)
    {
        // Reparse before block edits, whose generated prefixes use the new indentation.
        return Pass::Reparse(lists);
    }
    let reparse = !lists.is_empty();
    edits.extend(lists);
    // Keep the section as written if the edits would change what it renders.
    if !edits.is_empty() {
        match apply(content, &mut edits).filter(|edited| same_tree(tree.root(), edited)) {
            // Reparse for the lists nested in an item whose marker changed width.
            Some(edited) if reparse && edited != content => return Pass::Reparse(edits),
            Some(_) => {}
            None => edits.clear(),
        }
    }
    edits.extend(wording);
    Pass::Done(edits)
}

/// Move the `tags` past the text that `edits` replace before them.
fn shift(tags: &mut [Replaced], edits: &[Edit]) {
    for Replaced { range: tag, .. } in tags {
        let (mut added, mut removed) = (0, 0);
        for edit in edits.iter().filter(|edit| edit.range.end <= tag.start) {
            added += edit.text.len();
            removed += edit.range.len();
        }
        *tag = tag.start + added - removed..tag.end + added - removed;
    }
}

/// Whether `edited` parses to the tree of the original section, `root`.
fn same_tree(root: &Node<'_>, edited: &str) -> bool {
    let arena = Arena::new();
    same_node(root, Tree::parse(&arena, edited).root())
}

/// Whether two nodes render the same, whatever their positions, markers, and line breaks in text.
fn same_node(left: &Node<'_>, right: &Node<'_>) -> bool {
    let (left_runs, right_runs) = (runs(left), runs(right));
    same_data(left.data(), right.data())
        && left_runs.len() == right_runs.len()
        && left_runs.iter().zip(&right_runs).all(|runs| match runs {
            (Run::Text(left), Run::Text(right)) => left == right,
            (Run::Node(left), Run::Node(right)) => same_node(left, right),
            _ => false,
        })
}

/// A child of a node, or its text up to the next other child.
enum Run<'a> {
    Text(String),
    Node(&'a Node<'a>),
}

fn runs<'a>(node: &Node<'a>) -> Vec<Run<'a>> {
    let mut runs = Vec::new();
    for child in children(node) {
        let text = match child.data() {
            NodeData::Text(text) => text.get_literal(),
            NodeData::SoftLineBreak(_) => " ",
            _ => {
                runs.push(Run::Node(child));
                continue;
            }
        };
        if let Some(Run::Text(run)) = runs.last_mut() {
            run.push_str(text);
        } else {
            runs.push(Run::Text(text.to_string()));
        }
    }
    runs
}

/// Whether two nodes render the same around their children.
fn same_data(left: &NodeData<'_>, right: &NodeData<'_>) -> bool {
    if let (Some(left), Some(right)) = (code_block(left), code_block(right)) {
        return left == right;
    }
    match (left, right) {
        (NodeData::BulletList(left), NodeData::BulletList(right)) => {
            left.list_block.is_tight() == right.list_block.is_tight()
        }
        (NodeData::OrderedList(left), NodeData::OrderedList(right)) => {
            left.list_block.is_tight() == right.list_block.is_tight()
                && left.get_marker_start_number() == right.get_marker_start_number()
        }
        (NodeData::Heading(left), NodeData::Heading(right)) => {
            left.get_level() == right.get_level()
        }
        (NodeData::Code(left), NodeData::Code(right)) => left.get_literal() == right.get_literal(),
        (NodeData::HtmlBlock(left), NodeData::HtmlBlock(right)) => {
            left.get_literal() == right.get_literal()
        }
        (NodeData::HtmlInline(left), NodeData::HtmlInline(right)) => {
            left.get_literal() == right.get_literal()
        }
        (NodeData::Link(left), NodeData::Link(right)) => {
            left.get_destination() == right.get_destination()
                && left.get_title() == right.get_title()
        }
        (NodeData::Image(left), NodeData::Image(right)) => {
            left.get_destination() == right.get_destination()
                && left.get_title() == right.get_title()
        }
        (NodeData::LinkReferenceDefinition(left), NodeData::LinkReferenceDefinition(right)) => {
            left.get_label() == right.get_label()
                && left.get_destination() == right.get_destination()
                && left.get_title() == right.get_title()
        }
        (NodeData::CustomNode(left), NodeData::CustomNode(right)) => {
            let (left, right): (&dyn Any, &dyn Any) = (&**left, &**right);
            left.type_id() == right.type_id() && alignment(left) == alignment(right)
        }
        (NodeData::BlockQuote(_), NodeData::BlockQuote(_))
        | (NodeData::CustomBlock(_), NodeData::CustomBlock(_))
        | (NodeData::Document(_), NodeData::Document(_))
        | (NodeData::Emphasis(_), NodeData::Emphasis(_))
        | (NodeData::HardLineBreak(_), NodeData::HardLineBreak(_))
        | (NodeData::ListItem(_), NodeData::ListItem(_))
        | (NodeData::Paragraph(_), NodeData::Paragraph(_))
        | (NodeData::StrongEmphasis(_), NodeData::StrongEmphasis(_))
        | (NodeData::ThematicBreak(_), NodeData::ThematicBreak(_)) => true,
        _ => false,
    }
}

/// The info string and the text of a code block.
fn code_block<'a>(data: &NodeData<'a>) -> Option<(&'a str, &'a str)> {
    match data {
        NodeData::FencedCodeBlock(code) => Some((code.get_info(), code.get_literal())),
        NodeData::IndentedCodeBlock(code) => Some(("", code.get_literal())),
        _ => None,
    }
}

/// The alignment of a table cell, where it has one.
fn alignment(node: &dyn Any) -> Option<Alignment> {
    node.downcast_ref::<TableCell>()?.get_alignment()
}

/// A replacement of `range` in the Markdown content.
struct Edit {
    range: Range<usize>,
    text: Cow<'static, str>,
}

impl Edit {
    fn new(range: Range<usize>, text: impl Into<Cow<'static, str>>) -> Self {
        Self { range, text: text.into() }
    }
}

/// Apply `edits`, or return `None` if two of them overlap.
fn apply(content: &str, edits: &mut [Edit]) -> Option<String> {
    edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
    let mut output = String::with_capacity(content.len() + 16);
    let mut cursor = 0;
    for edit in edits.iter() {
        output.push_str(content.get(cursor..edit.range.start)?);
        output.push_str(&edit.text);
        cursor = edit.range.end;
    }
    output.push_str(&content[cursor..]);
    Some(output)
}

#[derive(Clone, Copy, Default)]
struct Scope {
    /// Directly in the document rather than in a container.
    root: bool,
    /// In emphasis, where nested emphasis keeps `*`.
    emphasized: bool,
    /// An ancestor item changed width and needs fresh child positions.
    reindented: bool,
    /// In an item of a loose list, where a blank line between its blocks changes nothing.
    loose: bool,
}

struct Normalizer<'t, 'a> {
    tree: &'t Tree<'a>,
    /// The text with its inline tags and escapes replaced.
    content: &'t str,
    /// The text as written.
    source: &'t str,
    options: JavadocOptions,
    edits: Vec<Edit>,
    lists: Vec<Edit>,
    /// The indentation of top-level paragraphs that reflow, which the output drops.
    margins: Vec<Edit>,
    /// The capitals and periods that `options` ask for, kept apart because they change the text.
    wording: Vec<Edit>,
}

impl<'a> Normalizer<'_, 'a> {
    fn children(&mut self, parent: &Node<'a>, scope: Scope) {
        // A blank line between the blocks of an item would loosen a tight list.
        let separable = parent.as_list_item().is_none() || scope.loose;
        for child in children(parent) {
            let scope =
                if child.as_list_block().is_some() { self.list(child, scope) } else { scope };
            if separable && let Some(previous) = child.get_previous() {
                self.separate_code(previous, child);
            }
            self.node(child, scope);
        }
    }

    fn node(&mut self, node: &'a Node<'a>, scope: Scope) {
        let Some(range) = self.tree.span(node) else {
            return;
        };
        let mut inner = Scope { root: false, ..scope };
        match node.data() {
            NodeData::FencedCodeBlock(_) | NodeData::IndentedCodeBlock(_)
                if !self.is_code(node) => {}
            NodeData::FencedCodeBlock(code) => self.fenced_code(node, code, range),
            NodeData::IndentedCodeBlock(code) => self.indented_code(node, code, range, scope),
            // The underline of a setext heading is a line of its own.
            NodeData::Heading(heading) if node.get_source_spans().len() > 1 => {
                self.setext_heading(node, heading, range);
            }
            NodeData::Emphasis(_) => {
                if !scope.emphasized {
                    self.delimiters(node, range, "*", "_");
                }
                inner.emphasized = true;
            }
            NodeData::StrongEmphasis(_) => self.delimiters(node, range, "__", "**"),
            NodeData::BulletList(_) | NodeData::OrderedList(_) => {
                inner.loose = node.as_list_block().is_some_and(|list| !list.is_tight());
            }
            NodeData::BlockQuote(_) => {
                for paragraph in children(node).filter(|child| child.as_paragraph().is_some()) {
                    self.capitalize(paragraph);
                    self.punctuate(paragraph);
                }
            }
            // The only custom block is a table.
            NodeData::CustomBlock(_) => self.table(node),
            NodeData::Paragraph(_)
                if scope.root
                    && markdown_reflow_start(node, &self.source[range.clone()]) == Some(0) =>
            {
                let source = &self.content[range.clone()];
                let indentation = source.len() - source.trim_start_matches([' ', '\t']).len();
                if indentation > 0 {
                    self.margins.push(Edit::new(range.start..range.start + indentation, ""));
                }
            }
            _ => {}
        }
        self.children(node, inner);
    }

    /// Capitalize the first word of `paragraph` with `capitalize-descriptions`.
    fn capitalize(&mut self, paragraph: &Node<'a>) {
        let Some(range) = paragraph
            .get_first_child()
            .filter(|child| self.options.capitalize_descriptions && child.as_text().is_some())
            .and_then(|text| self.tree.span(text))
        else {
            return;
        };
        let source = &self.content[range.clone()];
        // Text can start with Unicode whitespace, such as a no-break space.
        let mut word = source.split(char::is_whitespace).next().unwrap_or_default().to_string();
        capitalize_first(&mut word);
        if let Some(first) = word.get(..1)
            && !source.starts_with(first)
        {
            self.wording.push(Edit::new(range.start..range.start + 1, first.to_string()));
        }
    }

    /// End `paragraph` with a period with `description-with-dot: always`.
    fn punctuate(&mut self, paragraph: &Node<'a>) {
        let Some(range) = paragraph
            .get_last_child()
            .filter(|child| {
                self.options.description_with_dot == DescriptionWithDot::Always
                    && child.as_text().is_some()
            })
            .and_then(|text| self.tree.span(text))
        else {
            return;
        };
        // The position of the last text holds the whitespace after it.
        let mut text = self.content[range.clone()].trim_end_matches([' ', '\t']).to_string();
        let end = text.len();
        append_trailing_dot(&mut text, end);
        if text.len() > end {
            self.wording.push(Edit::new(range.start + end..range.start + end, "."));
        }
    }

    fn push(&mut self, mut group: Vec<Edit>) {
        group.retain(|edit| self.content[edit.range.clone()] != *edit.text);
        self.edits.extend(group);
    }

    /// `Title\n===` -> `# Title`.
    fn setext_heading(&mut self, node: &Node<'a>, heading: &Heading, range: Range<usize>) {
        let span = |child: Option<&Node<'a>>| self.tree.span(child?);
        let (Some(first), Some(last)) = (span(node.get_first_child()), span(node.get_last_child()))
        else {
            return;
        };
        let text = self.content[first.start..last.end].trim_end_matches([' ', '\t']);
        // A trailing `#` would become a closing sequence, and javadoc would read a trailing `\` as
        // an escaped line break. An `@` that starts its line, as of a block tag or an escape, and
        // a snippet on the line of the underline have to stay there.
        if text.ends_with(['#', '\\'])
            || iter::once(first.start)
                .chain(text.match_indices('\n').map(|(offset, _)| first.start + offset + 1))
                .any(|line| starts_with_at(&self.source[line..]))
            || self.source[range.end..].starts_with('{')
            || children(node).any(|child| child.as_hard_line_break().is_some())
        {
            return;
        }
        let mut group = vec![Edit::new(
            range.start..first.start,
            format!("{} ", "#".repeat(heading.get_level())),
        )];
        for (offset, _) in text.match_indices('\n') {
            let newline = first.start + offset;
            let start = self.content[..newline].trim_end_matches([' ', '\t']).len();
            let next = &self.content[newline + 1..];
            let end = newline + 1 + next.len()
                - quote_content(next).trim_start_matches([' ', '\t']).len();
            group.push(Edit::new(start..end, " "));
        }
        group.push(Edit::new(first.start + text.len()..range.end, ""));
        self.push(group);
    }

    /// `*text*` -> `_text_` and `__text__` -> `**text**`, unless a neighbor,
    /// a word, or text inside could pair with the new delimiters.
    fn delimiters(&mut self, node: &Node<'a>, range: Range<usize>, from: &str, to: &'static str) {
        let content = self.content;
        let width = from.len();
        let source = &content[range.clone()];
        if source.len() <= 2 * width || !source.starts_with(from) || !source.ends_with(from) {
            return;
        }
        let inside = &source[width..source.len() - width];
        let before = content[..range.start].chars().next_back();
        let after = content[range.end..].chars().next();
        let edges = [before, inside.chars().next(), inside.chars().next_back(), after];
        let in_word = |ch: Option<char>| {
            ch.is_some_and(|ch| !ch.is_whitespace() && !ch.is_ascii_punctuation())
        };
        let underscore = to == "_";
        if edges.iter().any(|ch| matches!(ch, Some('*' | '_')))
            || (underscore && (in_word(before) || in_word(after)))
            || self.text_contains(node, if underscore { '_' } else { '*' })
        {
            return;
        }
        self.push(vec![
            Edit::new(range.start..range.start + width, to),
            Edit::new(range.end - width..range.end, to),
        ]);
    }

    /// Whether text in `node`, outside code and nested delimiters, contains `ch`.
    fn text_contains(&self, node: &Node<'a>, ch: char) -> bool {
        children(node).any(|child| match child.data() {
            NodeData::Text(_) => {
                self.tree.span(child).is_some_and(|range| self.content[range].contains(ch))
            }
            _ => self.text_contains(child, ch),
        })
    }

    /// Pad cells to a common column width: `|a|bb|` -> `| a   | bb  |`.
    fn table(&mut self, table: &Node<'a>) {
        let content = self.content;
        let rows = children(table)
            .flat_map(children)
            .filter_map(|row| Some((row, self.row_text(row)?)))
            .map(|(row, range)| (self.cell_texts(row, &range), range))
            .collect::<Vec<_>>();
        let Some(header) = table.get_first_child().and_then(Node::get_first_child) else {
            return;
        };
        let align = children(header)
            .map(|cell| match cell.data() {
                NodeData::CustomNode(cell) => alignment(&**cell),
                _ => None,
            })
            .collect::<Vec<_>>();
        // A tag over several lines has no width.
        if rows.iter().any(|(_, row)| self.source[row.clone()].contains('\n')) {
            return;
        }
        // A `|` cannot go before an `@` that starts its line.
        if rows
            .iter()
            .any(|(_, row)| self.source[..row.end].rsplit('\n').next().is_some_and(starts_with_at))
        {
            return;
        }
        let mut widths = vec![3; align.len()];
        for (texts, _) in &rows {
            for (width, text) in widths.iter_mut().zip(texts) {
                *width = (*width).max(text_width(&self.source[text.clone()]));
            }
        }

        let mut group = Vec::new();
        for (texts, row) in &rows {
            let mut gap_start = row.start;
            let mut separator = String::from("| ");
            for (index, (text, width)) in texts.iter().zip(&widths).enumerate() {
                // A row whose position is that of a later line starts after its cells.
                if !content
                    .get(gap_start..text.start)
                    .is_some_and(|gap| is_cell_gap(gap, index > 0))
                {
                    return;
                }
                group.push(Edit::new(gap_start..text.start, separator));
                separator = format!("{:1$} | ", "", width - text_width(&self.source[text.clone()]));
                gap_start = text.end;
            }
            let mut last = separator.trim_end().to_string();
            for width in &widths[texts.len()..] {
                let _ = write!(last, " {:width$} |", "");
            }
            // javadoc drops the cells after the last column, which stay in the comment.
            if !is_cell_gap(&content[gap_start..row.end], false) {
                return;
            }
            group.push(Edit::new(gap_start..row.end, last));
        }
        let Some(delimiter) = self.delimiter_row(rows[0].1.end, &align, &widths) else {
            return;
        };
        group.push(delimiter);
        self.push(group);
    }

    /// The range of the table row `row`, without the indentation before it.
    fn row_text(&self, row: &Node<'a>) -> Option<Range<usize>> {
        let range = self.tree.span(row)?;
        let source = &self.content[range.clone()];
        Some(range.end - source.trim_start_matches([' ', '\t']).len()..range.end)
    }

    /// The range of the text in each cell that `row` holds, at `range`.
    fn cell_texts(&self, row: &Node<'a>, range: &Range<usize>) -> Vec<Range<usize>> {
        let mut end = range.start;
        children(row)
            .map_while(|cell| {
                // A cell has no position when nothing, not even a space, is between its pipes,
                // or when the row ends before it.
                let cell = self.tree.span(cell).or_else(|| {
                    let rest = self.content[end..range.end].strip_prefix('|')?;
                    (!rest.is_empty()).then_some(end + 1..end + 1)
                })?;
                end = cell.end;
                let source = &self.content[cell.clone()];
                let text = source.trim_matches([' ', '\t']);
                let start = if text.is_empty() {
                    // An empty cell sits after its `|` and one space.
                    cell.start + usize::from(source.starts_with(' '))
                } else {
                    cell.end - source.trim_start_matches([' ', '\t']).len()
                };
                Some(start..start + text.len())
            })
            .collect()
    }

    /// Rewrite the delimiter row, the line after the header, which the tree
    /// leaves out.
    fn delimiter_row(
        &self,
        header_end: usize,
        align: &[Option<Alignment>],
        widths: &[usize],
    ) -> Option<Edit> {
        let content = self.content;
        let line_start = header_end + content[header_end..].find('\n')? + 1;
        let line = content[line_start..].split('\n').next().unwrap_or_default();
        let start = line_start + line.len() - quote_content(line).trim_start().len();
        let end = line_start + line.trim_end().len();
        let columns = content[start..end].split('|').filter(|column| !column.trim().is_empty());
        // The header can have fewer cells than the delimiter row, whose other columns have no use.
        if !is_delimiter_row(&content[start..end]) || columns.count() != align.len() {
            return None;
        }
        let mut delimiter = String::from("|");
        for (align, width) in align.iter().zip(widths) {
            let (left, right) = match align {
                Some(Alignment::Left) => (":", ""),
                Some(Alignment::Right) => ("", ":"),
                Some(Alignment::Center) => (":", ":"),
                None => ("", ""),
            };
            let dashes = "-".repeat(width - left.len() - right.len());
            let _ = write!(delimiter, " {left}{dashes}{right} |");
        }
        Some(Edit::new(start..end, delimiter))
    }
}

/// Whether `line` starts with an `@`, as of a block tag or an escape such as `@@`.
fn starts_with_at(line: &str) -> bool {
    line.trim_start_matches([' ', '\t']).starts_with('@')
}

/// Whether `gap` holds only spaces around one `|`, which only a row's edge
/// may leave out.
fn is_cell_gap(gap: &str, between_cells: bool) -> bool {
    let pipes = gap.bytes().filter(|byte| *byte == b'|').count();
    gap.bytes().all(|byte| matches!(byte, b'|' | b' ' | b'\t'))
        && (pipes == 1 || (pipes == 0 && !between_cells))
}

fn text_width(text: &str) -> usize {
    robusta_formatter_core::text_width(text, IndentWidth::default()) as usize
}

#[cfg(test)]
mod tests;
