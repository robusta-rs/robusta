use std::any::Any;
use std::borrow::Cow;
use std::fmt::Write as _;
use std::ops::Range;

use robusta_commonmark_java::{
    Arena,
    ext::gfm::tables::{Alignment, TableCell},
    node::{Heading, Node, NodeData},
};

use robusta_formatter_core::IndentWidth;
use robusta_javadoc::markdown::{
    Tree, children, columns, is_delimiter_row, quote_content, remove_margin, sections,
};
use robusta_javadoc::{Structure, Tag, markdown_reflow_start};

use super::normalize::capitalize_first;

mod code;
mod lists;

/// The structure of a Markdown comment's `content` after normalization.
pub fn normalized_structure(content: &str, capitalize: bool) -> Structure {
    let structure = Structure::from_markdown(content);
    match normalize(content, &structure, capitalize) {
        Some(normalized) => Structure::from_markdown(&normalized),
        None => structure,
    }
}

/// Normalize headings, emphasis, lists, tables, and code blocks, or return
/// `None` when nothing changes.
fn normalize(content: &str, structure: &Structure, capitalize: bool) -> Option<String> {
    if !has_markup(content) {
        return None;
    }
    let sections = sections(content, structure.tags());
    // Tags are not Markdown, so no rule edits inside one.
    let mut protected = structure
        .literal_ranges()
        .iter()
        .filter(|range| content[range.start..].starts_with("{@"))
        .cloned()
        .collect::<Vec<_>>();
    protected.extend(structure.tags().iter().map(Tag::range));
    let mut edits = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        let protected = ranges_in(&protected, section);
        // Block tag descriptions keep their case.
        let capitalize = capitalize && index == 0;
        let found = section_edits(&content[section.clone()], &protected, capitalize);
        edits.extend(found.into_iter().map(|edit| Edit {
            range: edit.range.start + section.start..edit.range.end + section.start,
            ..edit
        }));
    }
    // A code line rewritten under its block's prefix can indent the least-indented line.
    apply(content, &mut edits)
        .map(|normalized| remove_margin(&normalized))
        .filter(|normalized| normalized != content)
}

/// The `ranges` that start in `section`, relative to it and cut at its end.
pub(super) fn ranges_in(ranges: &[Range<usize>], section: &Range<usize>) -> Vec<Range<usize>> {
    ranges
        .iter()
        .filter(|range| section.contains(&range.start))
        .map(|range| range.start - section.start..range.end.min(section.end) - section.start)
        .collect()
}

/// Whether any rule could apply. Plain prose skips the Markdown parser.
fn has_markup(content: &str) -> bool {
    if content.contains(['*', '|']) || content.contains("__") {
        return true;
    }
    let mut block_start = true;
    content.split('\n').any(|line| {
        let line = quote_content(line);
        let text = line.trim_start_matches([' ', '\t']);
        // Indented code cannot interrupt a paragraph, but can follow a heading.
        let code = block_start && columns(&line[..line.len() - text.len()]) >= 4;
        let number = text.trim_start_matches(|ch: char| ch.is_ascii_digit());
        let marker = text.starts_with(['-', '+', '=', '`', '~'])
            || (number.len() < text.len() && number.starts_with(['.', ')']));
        block_start = text.is_empty() || text.starts_with('#');
        code || marker
    })
}

/// The edits for one Markdown `section`, outside its `protected` ranges.
fn section_edits(section: &str, protected: &[Range<usize>], capitalize: bool) -> Vec<Edit> {
    let mut content = Cow::Borrowed(section);
    let mut protected = protected.to_vec();
    loop {
        match pass_edits(&content, &mut protected, capitalize) {
            Pass::Reparse(edited) => content = Cow::Owned(edited),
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
    /// The section with some of its edits, whose other edits need the positions in it.
    Reparse(String),
    Done(Vec<Edit>),
}

fn pass_edits(content: &str, protected: &mut [Range<usize>], capitalize: bool) -> Pass {
    let arena = Arena::new();
    let tree = Tree::parse(&arena, content);
    let mut normalizer = Normalizer {
        tree: &tree,
        content,
        protected,
        capitalize,
        groups: Vec::new(),
        lists: Vec::new(),
        margins: Vec::new(),
        capitals: Vec::new(),
    };
    normalizer.children(tree.root(), Scope { root: true, ..Scope::default() });
    let Normalizer { groups, lists, margins, capitals, .. } = normalizer;
    let outside = |edit: &Edit| edit.outside(protected);
    let mut lists =
        lists.into_iter().filter(|group| group.iter().all(outside)).flatten().collect::<Vec<_>>();
    // A shorter marker can reach a paragraph after its list, whose indentation the output
    // drops anyway.
    if !lists.is_empty() {
        lists.extend(margins.into_iter().filter(outside));
    }
    let mut edits =
        groups.into_iter().filter(|group| group.iter().all(outside)).flatten().collect::<Vec<_>>();
    let capitals = capitals.into_iter().filter(outside).collect::<Vec<_>>();
    if !lists.is_empty()
        && let Some(edited) = apply(content, &mut lists).filter(|edited| edited != content)
        && same_tree(tree.root(), &edited)
    {
        // Reparse before block edits, whose generated prefixes use the new indentation.
        shift(protected, &lists);
        return Pass::Reparse(edited);
    }
    let reparse = !lists.is_empty();
    edits.extend(lists);
    // Keep the section as written if the edits would change what it renders.
    if !edits.is_empty() {
        match apply(content, &mut edits).filter(|edited| same_tree(tree.root(), edited)) {
            // Reparse for the lists nested in an item whose marker changed width.
            Some(edited) if reparse && edited != content => {
                shift(protected, &edits);
                return Pass::Reparse(edited);
            }
            Some(_) => {}
            None => edits.clear(),
        }
    }
    edits.extend(capitals);
    Pass::Done(edits)
}

/// Move the `protected` ranges past the text that `edits` replace before them.
fn shift(protected: &mut [Range<usize>], edits: &[Edit]) {
    for range in protected {
        for point in [&mut range.start, &mut range.end] {
            let original = *point;
            for edit in edits {
                if edit.range.end <= original {
                    *point = *point + edit.text.len() - edit.range.len();
                }
            }
        }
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

    /// Whether the edit replaces or inserts text inside `range`.
    fn touches(&self, range: &Range<usize>) -> bool {
        range.start < self.range.end.max(self.range.start + 1) && self.range.start < range.end
    }

    /// Whether the edit leaves every `protected` range as written.
    fn outside(&self, protected: &[Range<usize>]) -> bool {
        !protected.iter().any(|range| self.touches(range))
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
    content: &'t str,
    /// The ranges no edit may touch, such as tags.
    protected: &'t [Range<usize>],
    capitalize: bool,
    /// Edits, grouped by the rule application that needs all of them.
    groups: Vec<Vec<Edit>>,
    lists: Vec<Vec<Edit>>,
    /// The indentation of top-level paragraphs that reflow, which the output drops.
    margins: Vec<Edit>,
    /// Capitalized list items, kept apart because they change the text.
    capitals: Vec<Edit>,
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
            // The only custom block is a table.
            NodeData::CustomBlock(_) => self.table(node),
            NodeData::Paragraph(_)
                if scope.root
                    && markdown_reflow_start(node, &self.content[range.clone()]) == Some(0) =>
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

    fn push(&mut self, mut group: Vec<Edit>) {
        group.retain(|edit| self.content[edit.range.clone()] != *edit.text);
        if !group.is_empty() {
            self.groups.push(group);
        }
    }

    /// `Title\n===` -> `# Title`.
    fn setext_heading(&mut self, node: &Node<'a>, heading: &Heading, range: Range<usize>) {
        let span = |child: Option<&Node<'a>>| self.tree.span(child?);
        let (Some(first), Some(last)) = (span(node.get_first_child()), span(node.get_last_child()))
        else {
            return;
        };
        let text = self.content[first.start..last.end].trim_end_matches([' ', '\t']);
        // A trailing `#` would become a closing sequence.
        if text.ends_with('#') || children(node).any(|child| child.as_hard_line_break().is_some()) {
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
        let mut widths = vec![3; align.len()];
        for (texts, _) in &rows {
            for (width, text) in widths.iter_mut().zip(texts) {
                *width = (*width).max(text_width(&content[text.clone()]));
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
                separator = format!("{:1$} | ", "", width - text_width(&content[text.clone()]));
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
