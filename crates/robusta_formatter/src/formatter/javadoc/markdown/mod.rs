use std::borrow::Cow;
use std::fmt::Write as _;
use std::ops::Range;

use markdown::mdast::{AlignKind, Heading, List, Node, Table, TableCell};

use robusta_formatter_core::IndentWidth;
use robusta_javadoc::markdown::{
    code_gap, columns, indented_range, is_delimiter_row, parse, quote_content, remove_margin,
    sections, setext, span,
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
        let Some(mut root) = parse(&content) else {
            return Vec::new();
        };
        let mut normalizer = Normalizer {
            content: &content,
            protected: &protected,
            capitalize,
            groups: Vec::new(),
            lists: Vec::new(),
            margins: Vec::new(),
            capitals: Vec::new(),
        };
        normalizer.children(&root, Scope { root: true, ..Scope::default() });
        let outside = |edit: &Edit| edit.outside(&protected);
        let mut lists = normalizer
            .lists
            .into_iter()
            .filter(|group| group.iter().all(outside))
            .flatten()
            .collect::<Vec<_>>();
        // A shorter marker can reach a paragraph after its list, whose indentation the output
        // drops anyway.
        if !lists.is_empty() {
            lists.extend(normalizer.margins.into_iter().filter(outside));
        }
        if !lists.is_empty()
            && let Some(edited) = apply(&content, &mut lists).filter(|edited| edited != &*content)
            && same_tree(&mut root, &edited)
        {
            // Reparse before block edits, whose generated prefixes use the new indentation.
            shift(&mut protected, &lists);
            content = Cow::Owned(edited);
            continue;
        }
        let reparse = !lists.is_empty();
        let mut edits = lists;
        edits.extend(
            normalizer.groups.into_iter().filter(|group| group.iter().all(outside)).flatten(),
        );
        // Keep the section as written if the edits would change what it renders.
        if !edits.is_empty() {
            match apply(&content, &mut edits).filter(|edited| same_tree(&mut root, edited)) {
                // Reparse for the lists nested in an item whose marker changed width.
                Some(edited) if reparse && edited != *content => {
                    shift(&mut protected, &edits);
                    content = Cow::Owned(edited);
                    continue;
                }
                Some(_) => {}
                None => edits.clear(),
            }
        }
        edits.extend(normalizer.capitals.into_iter().filter(outside));
        return if matches!(content, Cow::Borrowed(_)) {
            edits
        } else {
            apply(&content, &mut edits)
                .map_or_default(|edited| vec![Edit::new(0..section.len(), edited)])
        };
    }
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
fn same_tree(root: &mut Node, edited: &str) -> bool {
    let Some(mut edited) = parse(edited) else {
        return false;
    };
    strip(root);
    strip(&mut edited);
    *root == edited
}

/// Drop what the edits may change without changing the rendering: positions,
/// line breaks in text, a short table row's missing cells, and which item of a
/// loose list holds a blank line.
fn strip(node: &mut Node) {
    node.position_set(None);
    match node {
        Node::Text(text) if text.value.contains('\n') => {
            let mut bytes = std::mem::take(&mut text.value).into_bytes();
            for byte in bytes.iter_mut().filter(|byte| **byte == b'\n') {
                *byte = b' ';
            }
            text.value = String::from_utf8(bytes).expect("an ASCII swap keeps UTF-8 valid");
        }
        Node::List(list) if is_loose(list) => {
            list.spread = true;
            for item in &mut list.children {
                if let Node::ListItem(item) = item {
                    item.spread = false;
                }
            }
        }
        Node::Table(table) => {
            let columns = table.align.len();
            for row in &mut table.children {
                if let Some(cells) = row.children_mut()
                    && cells.len() < columns
                {
                    cells.resize_with(columns, || {
                        Node::TableCell(TableCell { children: Vec::new(), position: None })
                    });
                }
            }
        }
        _ => {}
    }
    for child in node.children_mut().into_iter().flatten() {
        strip(child);
    }
}

/// Whether blank lines separate the items of `list` or the blocks of one of them, which
/// CommonMark reads as a loose list.
fn is_loose(list: &List) -> bool {
    list.spread
        || list.children.iter().any(|item| matches!(item, Node::ListItem(item) if item.spread))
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
    /// The preceding paragraph, if a table could interrupt it.
    paragraph_end: Option<usize>,
    /// In emphasis, where nested emphasis keeps `*`.
    emphasized: bool,
    /// An ancestor item changed width and needs fresh child positions.
    reindented: bool,
    /// In an item of a loose list, where a blank line between its blocks changes nothing.
    loose: bool,
}

struct Normalizer<'a> {
    content: &'a str,
    /// The ranges no edit may touch, such as tags.
    protected: &'a [Range<usize>],
    capitalize: bool,
    /// Edits, grouped by the rule application that needs all of them.
    groups: Vec<Vec<Edit>>,
    lists: Vec<Vec<Edit>>,
    /// The indentation of top-level paragraphs that reflow, which the output drops.
    margins: Vec<Edit>,
    /// Capitalized list items, kept apart because they change the text.
    capitals: Vec<Edit>,
}

impl Normalizer<'_> {
    fn children(&mut self, parent: &Node, scope: Scope) {
        let Some(children) = parent.children() else {
            return;
        };
        // A blank line between the blocks of an item would loosen a tight list.
        let separable = !matches!(parent, Node::ListItem(_)) || scope.loose;
        let mut previous = None;
        for (index, child) in children.iter().enumerate() {
            let scope = if matches!(child, Node::List(_)) {
                self.list(children, index, scope)
            } else {
                scope
            };
            // markdown-rs can split indented container code into paragraphs and code siblings.
            if indented_range(child, self.content).is_some_and(|range| {
                matches!(child, Node::Paragraph(_))
                    || [index.checked_sub(1), index.checked_add(1)].into_iter().flatten().any(
                        |index| {
                            let Some(other) = children
                                .get(index)
                                .and_then(|node| indented_range(node, self.content))
                            else {
                                return false;
                            };
                            let gap = range.end.min(other.end)..range.start.max(other.start);
                            code_gap(&self.content[gap])
                        },
                    )
            }) {
                previous = None;
                continue;
            }
            if separable && let Some(previous) = previous {
                self.separate_code(previous, child);
            }
            previous = Some(child);
            let paragraph_end = index.checked_sub(1).and_then(|index| match &children[index] {
                node @ Node::Paragraph(_) => span(node).map(|range| range.end),
                _ => None,
            });
            self.node(child, children.get(index + 1), Scope { paragraph_end, ..scope });
        }
    }

    fn node(&mut self, node: &Node, next: Option<&Node>, scope: Scope) {
        let Some(range) = span(node) else {
            return;
        };
        let mut inner = Scope { root: false, ..scope };
        match node {
            Node::Code(code) => self.code_block(code, range),
            Node::Heading(heading) if setext(node, self.content) => {
                self.setext_heading(heading, range);
            }
            Node::Emphasis(_) => {
                if !scope.emphasized {
                    self.delimiters(node, range, "*", "_");
                }
                inner.emphasized = true;
            }
            Node::Strong(_) => self.delimiters(node, range, "__", "**"),
            Node::List(list) => inner.loose = is_loose(list),
            Node::Table(table) => self.table(table, scope.paragraph_end),
            Node::Paragraph(_)
                if scope.root && markdown_reflow_start(node, next, self.content) == Some(0) =>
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
    fn setext_heading(&mut self, heading: &Heading, range: Range<usize>) {
        let (Some(first), Some(last)) =
            (heading.children.first().and_then(span), heading.children.last().and_then(span))
        else {
            return;
        };
        let text = &self.content[first.start..last.end];
        // A trailing `#` would become a closing sequence.
        if text.ends_with('#')
            || heading.children.iter().any(|child| matches!(child, Node::Break(_)))
        {
            return;
        }
        let mut group = vec![Edit::new(
            range.start..first.start,
            format!("{} ", "#".repeat(usize::from(heading.depth))),
        )];
        for (offset, _) in text.match_indices('\n') {
            let newline = first.start + offset;
            let start = self.content[..newline].trim_end_matches([' ', '\t']).len();
            let next = &self.content[newline + 1..];
            let end = newline + 1 + next.len()
                - quote_content(next).trim_start_matches([' ', '\t']).len();
            group.push(Edit::new(start..end, " "));
        }
        group.push(Edit::new(last.end..range.end, ""));
        self.push(group);
    }

    /// `*text*` -> `_text_` and `__text__` -> `**text**`, unless a neighbor,
    /// a word, or text inside could pair with the new delimiters.
    fn delimiters(&mut self, node: &Node, range: Range<usize>, from: &str, to: &'static str) {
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
            || text_contains(node, content, if underscore { '_' } else { '*' })
        {
            return;
        }
        self.push(vec![
            Edit::new(range.start..range.start + width, to),
            Edit::new(range.end - width..range.end, to),
        ]);
    }

    /// Pad cells to a common column width: `|a|bb|` -> `| a   | bb  |`.
    fn table(&mut self, table: &Table, paragraph_end: Option<usize>) {
        let content = self.content;
        let rows = table
            .children
            .iter()
            .map(|row| Some((span(row)?, self.cell_texts(row, table.align.len())?)))
            .collect::<Option<Vec<_>>>();
        let Some(rows) = rows.filter(|rows| !rows.is_empty()) else {
            return;
        };
        // javadoc reads a table right after a line of text as part of that paragraph.
        if paragraph_end.is_some_and(|end| {
            content[end..rows[0].0.start].bytes().filter(|byte| *byte == b'\n').count() < 2
        }) {
            return;
        }
        let mut widths = vec![3; table.align.len()];
        for (_, texts) in &rows {
            for (width, text) in widths.iter_mut().zip(texts) {
                *width = (*width).max(text_width(&content[text.clone()]));
            }
        }

        let mut group = Vec::new();
        for (row, texts) in &rows {
            let trailing = &content[row.end..];
            let row_end = row.end + trailing.len() - trailing.trim_start_matches([' ', '\t']).len();
            let mut gap_start = row.start;
            let mut separator = String::from("| ");
            for (index, (text, width)) in texts.iter().zip(&widths).enumerate() {
                if !is_cell_gap(&content[gap_start..text.start], index > 0) {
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
            if !is_cell_gap(&content[gap_start..row_end], false) {
                return;
            }
            group.push(Edit::new(gap_start..row_end, last));
        }
        let Some(delimiter) = self.delimiter_row(rows[0].0.end, &table.align, &widths) else {
            return;
        };
        group.push(delimiter);
        self.push(group);
    }

    /// The content range of each cell in `row`, or `None` for a row with more
    /// cells than the table has columns, which javadoc drops.
    fn cell_texts(&self, row: &Node, columns: usize) -> Option<Vec<Range<usize>>> {
        let cells = row.children().filter(|cells| cells.len() <= columns)?;
        cells
            .iter()
            .map(|cell| {
                let children = cell.children()?;
                if let (Some(first), Some(last)) =
                    (children.first().and_then(span), children.last().and_then(span))
                {
                    return Some(first.start..last.end);
                }
                // An empty cell sits after its `|` and one space.
                let cell_range = span(cell)?;
                let cell = &self.content[cell_range.clone()];
                let pipe = usize::from(cell.starts_with('|'));
                let start = cell_range.start + pipe + usize::from(cell[pipe..].starts_with(' '));
                Some(start..start)
            })
            .collect()
    }

    /// Rewrite the delimiter row, the line after the header, which the tree
    /// leaves out.
    fn delimiter_row(
        &self,
        header_end: usize,
        align: &[AlignKind],
        widths: &[usize],
    ) -> Option<Edit> {
        let content = self.content;
        let line_start = header_end + content[header_end..].find('\n')? + 1;
        let line = content[line_start..].split('\n').next().unwrap_or_default();
        let start = line_start + line.len() - quote_content(line).trim_start().len();
        let end = line_start + line.trim_end().len();
        if !is_delimiter_row(&content[start..end]) {
            return None;
        }
        let mut delimiter = String::from("|");
        for (align, width) in align.iter().zip(widths) {
            let (left, right) = match align {
                AlignKind::Left => (":", ""),
                AlignKind::Right => ("", ":"),
                AlignKind::Center => (":", ":"),
                AlignKind::None => ("", ""),
            };
            let dashes = "-".repeat(width - left.len() - right.len());
            let _ = write!(delimiter, " {left}{dashes}{right} |");
        }
        Some(Edit::new(start..end, delimiter))
    }
}

/// Whether text in `node`, outside code and nested delimiters, contains `ch`.
fn text_contains(node: &Node, content: &str, ch: char) -> bool {
    node.children().is_some_and(|children| {
        children.iter().any(|child| match child {
            Node::Text(_) => span(child).is_some_and(|range| content[range].contains(ch)),
            _ => text_contains(child, content, ch),
        })
    })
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
