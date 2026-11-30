use std::ops::Range;

use markdown::{ParseOptions, mdast::Node, to_mdast};

use super::{BREAK, Repair, after_list_marker, underline::underline_line};
use crate::markdown::{
    columns, continuation_prefix, indented_range, quote_columns, quoted_indent, span,
};

/// The text that makes markdown-rs continue, with `block` on a lazy line, the paragraph that
/// `before` leaves open in a container. A lazy line continues such a paragraph unless it starts
/// a block that can interrupt one, but markdown-rs closes the container before complete HTML,
/// as in `- a\n<b>`, and before a line that starts like a fence or HTML, as in `- a\n~`.
pub fn continuation<'a>(before: &Node, block: &Node, content: &'a str) -> Option<Repair<'a>> {
    let (paragraph, start) = (last_paragraph(before, content)?, span(block)?.start);
    if content[paragraph.end..start].matches('\n').count() != 1
        || !continues_paragraph(block, content)
    {
        return None;
    }
    let line = content[..start].rfind('\n')? + 1;
    // The containers would make a last line of underline marks underline the paragraph, as in
    // `> a\n--`, which markdown-rs reads lazily before a line ending.
    if underline_line(&content[line..]) {
        return Some((content.len(), "\n".into()));
    }
    lazy_line_containers(content, paragraph.start, line)
}

/// The paragraph that a block quote or list ends with, through the containers it ends with,
/// from the first of the definitions that markdown-rs reads at its start.
fn last_paragraph(node: &Node, content: &str) -> Option<Range<usize>> {
    if !matches!(node, Node::Blockquote(_) | Node::List(_)) {
        return None;
    }
    let mut children = node.children()?;
    while let Some(last @ (Node::Blockquote(_) | Node::List(_) | Node::ListItem(_))) =
        children.last()
    {
        children = last.children()?;
    }
    let paragraph = |node: &Node| {
        matches!(node, Node::Paragraph(_) | Node::Definition(_))
            && indented_range(node, content).is_none()
    };
    let (last, before) = children.split_last().filter(|(last, _)| paragraph(last))?;
    Some(with_definitions(before, span(last)?, content))
}

/// `range`, a paragraph's, from the first of the definitions right before it in `before` that
/// markdown-rs reads at its start.
fn with_definitions(before: &[Node], mut range: Range<usize>, content: &str) -> Range<usize> {
    for definition in before.iter().rev() {
        match span(definition) {
            Some(previous)
                if matches!(definition, Node::Definition(_))
                    && indented_range(definition, content).is_none()
                    && content[previous.end..range.start].matches('\n').count() == 1 =>
            {
                range.start = previous.start;
            }
            _ => break,
        }
    }
    range
}

/// A break, behind the containers of the paragraph at `index` in `container`, before the first
/// lazy line after a line ending in a pipe that does not continue it. markdown-rs tries that
/// pipe line as the head row of a table, and when the next line lacks the containers, the failed
/// table leaves the next HTML start reading as a closing tag, as in `- |-|\n<pre`, and the next
/// head row with a cell too many. A line with the containers clears that, and a lazy line that
/// continues the paragraph clears it itself.
pub fn after_head_row<'a>(container: &Node, index: usize, content: &'a str) -> Option<Repair<'a>> {
    let children = container
        .children()
        .filter(|_| matches!(container, Node::ListItem(_) | Node::Blockquote(_)))?;
    let range = span(&children[index]).filter(|_| matches!(children[index], Node::Paragraph(_)))?;
    // The line after the paragraph, which it does not continue, is one of the lines to check.
    let end = content[range.end..].find('\n').map_or(range.end, |newline| range.end + newline + 1);
    let mut lines = content[range.start..end]
        .match_indices('\n')
        .map(move |(newline, _)| range.start + newline + 1)
        // Only an HTML start or a head row from the line on reads what the failed table leaves.
        .filter(|line| {
            content[..line - 1].trim_end_matches([' ', '\t']).ends_with('|')
                && content[*line..].contains(['<', '|'])
        })
        .peekable();
    lines.peek()?;
    // The paragraph's first line holds every container, unless it continues a definition.
    let held = with_definitions(&children[..index], range.clone(), content).start;
    let first = content[..held].rfind('\n').map_or(0, |newline| newline + 1);
    let (quotes, indent) = quoted_indent(&content[first..held]);
    lines.find_map(|line| {
        let line_end = content[line..].find('\n').map_or(content.len(), |end| line + end);
        let (shared, line_indent, text) = quoted_text(&content[line..line_end], quotes);
        // Four columns in, the list items that the line still continues decide how it reads.
        if shared == quotes && line_indent >= indent || line_indent >= 4 {
            return None;
        }
        (!continues_lazily(text))
            .then(|| (line - 1, format!("\n{}{BREAK}", continuation_prefix(content, held)).into()))
    })
}

/// The number of quote markers, up to `quotes`, that `line` starts with, each fewer than four
/// columns after the content of the one before, the columns from the content of the last of
/// them to the text after it, and that text. A marker takes the space or tab column after it.
fn quoted_text(line: &str, quotes: usize) -> (usize, usize, &str) {
    let (mut shared, mut column) = (0, 0);
    let mut text = line.trim_start_matches([' ', '\t']);
    while shared < quotes && text.starts_with('>') {
        let after = line.len() - text.len() + 1;
        if columns(&line[..after - 1]) - column >= 4 {
            break;
        }
        shared += 1;
        column = columns(&line[..after]) + usize::from(line[after..].starts_with([' ', '\t']));
        text = line[after..].trim_start_matches([' ', '\t']);
    }
    (shared, columns(&line[..line.len() - text.len()]) - column, text)
}

/// Whether `block` reads as paragraph text after a paragraph line: a paragraph, or HTML that
/// cannot interrupt one, which no extension changes.
fn continues_paragraph(block: &Node, content: &str) -> bool {
    match (block, span(block)) {
        (Node::Paragraph(_), _) => true,
        (Node::Html(_), Some(range)) => {
            // The block can start inside a tab that its container takes part of.
            let line = content[range.start..].split('\n').next().unwrap_or_default();
            continues_lazily(line.trim_start_matches([' ', '\t']))
        }
        _ => false,
    }
}

/// Whether `line` continues a paragraph as a lazy line: it reads as paragraph text after a
/// paragraph line, or as an underline that is no thematic break, since no lazy line underlines,
/// and starts no list item, as any can on a lazy line.
fn continues_lazily(line: &str) -> bool {
    if after_list_marker(line.trim_start_matches([' ', '\t'])).is_some() {
        return false;
    }
    let read = |text: &str| to_mdast(text, &ParseOptions::default()).ok();
    match read(&format!("a\n{line}")).as_ref().and_then(Node::children).map(Vec::as_slice) {
        Some([Node::Paragraph(_)]) => true,
        Some([Node::Heading(_)]) => !read(line).is_some_and(|root| {
            matches!(root.children().map(Vec::as_slice), Some([Node::ThematicBreak(_)]))
        }),
        _ => false,
    }
}

/// The quote markers and indentation that the lazy line at `line` lacks to continue the
/// containers of the paragraph or setext heading at `paragraph`. Missing quote markers go after
/// the last one the line has, and indentation alone before its text.
pub fn lazy_line_containers(content: &str, paragraph: usize, line: usize) -> Option<Repair<'_>> {
    let text = line + content[line..].find(|ch| !matches!(ch, ' ' | '\t' | '>'))?;
    let first = content[..paragraph].rfind('\n').map_or(0, |newline| newline + 1);
    let (quotes, end) = quote_columns(&content[first..paragraph]);
    let (matched, mut column) = quote_columns(&content[line..text]);
    let missing = quotes.get(matched.len()..)?;
    let start = match (matched.len(), missing.is_empty()) {
        (count, false) if count > 0 => {
            line + content[line..text].match_indices('>').nth(count - 1)?.0 + 1
        }
        (_, false) => line,
        (_, true) => text,
    };
    column = column.min(columns(&content[line..start]));
    // Columns count from the content of the last quote the line shares with the paragraph line,
    // whose marker takes the first space after it.
    let (mut from, mut base) = match matched.len() {
        0 => (0, 0),
        count => (matched[count - 1].0 + 2, quotes[count - 1].1),
    };
    let mut insert = String::new();
    for &(marker, quote_content) in missing {
        let at = (from + marker).checked_sub(base)?;
        insert.extend(std::iter::repeat_n(' ', at.checked_sub(column)?));
        insert.push_str("> ");
        column = at + 2;
        (from, base) = (column, quote_content);
    }
    let at = (from + end).checked_sub(base)?;
    insert.extend(std::iter::repeat_n(' ', at.saturating_sub(column)));
    (!insert.is_empty()).then(|| (start, insert.into()))
}
