use markdown::mdast::Node;

use super::{
    BREAK, Repair, break_before, guard_repair,
    lazy::{continues_lazily, with_definitions},
};
use crate::markdown::{columns, continuation_prefix, quoted_indent, span};

/// The text that keeps markdown-rs from reading the first table in `node` whose head row a link
/// reference definition takes, where `read_with` reads the content with one more repair. A
/// definition's lines are no paragraph text for a table to head, so the delimiter row reads as
/// the line after the definition: indentation keeps it in a definition that takes it too, as in
/// `[a]:\n|-|`, and a break before it starts a paragraph after one that does not, as in
/// `[a]: b\n|-|`.
pub fn definition_head<'a>(
    node: &Node,
    content: &'a str,
    read_with: &dyn Fn(Repair<'a>) -> Option<Node>,
) -> Option<Repair<'a>> {
    let children = node.children()?;
    for (index, child) in children.iter().enumerate() {
        if let Node::Table(_) = child
            && let Some(head) = span(child)
            && definition_start(&children[..index], head.start, content)
            && let Some(line) =
                content[head.start..].find('\n').map(|newline| head.start + newline + 1)
            && let Some(text) = content[line..].find(|ch| !matches!(ch, ' ' | '\t' | '>'))
        {
            let text = line + text;
            // A quote marker takes the first space as its own.
            let indent = if content[..text].ends_with('>') { "     " } else { "    " };
            let reading = read_with((text, indent.into()))?;
            if in_definition(&reading, text) {
                return Some((text, indent.into()));
            }
            if in_definition(&reading, head.start) {
                return Some(break_before(content, line, text));
            }
        }
        if let Some(repair) = definition_head(child, content, read_with) {
            return Some(repair);
        }
    }
    None
}

/// Whether the paragraph that the line at `start`, after the `before` blocks, continues starts
/// with `[` after its indentation, as a link reference definition does.
fn definition_start(before: &[Node], start: usize, content: &str) -> bool {
    let mut first = start;
    for block in before.iter().rev() {
        match span(block) {
            Some(range)
                if matches!(block, Node::Paragraph(_) | Node::Definition(_))
                    && content[range.end..first].matches('\n').count() == 1 =>
            {
                first = range.start;
            }
            _ => break,
        }
    }
    content[first..].trim_start_matches([' ', '\t']).starts_with('[')
}

/// Whether a link reference definition in `node` holds the text at `offset`.
fn in_definition(node: &Node, offset: usize) -> bool {
    span(node).is_some_and(|range| range.contains(&offset))
        && (matches!(node, Node::Definition(_))
            || node.children().into_iter().flatten().any(|child| in_definition(child, offset)))
}

/// A break, behind the containers of the paragraph at `index` in `container`, before the first
/// line after a line ending in a pipe that opens a container inside `container`, or that is lazy
/// and does not continue the paragraph. markdown-rs tries that pipe line as the head row of a
/// table, and when the next line opens a container or lacks the containers, the failed table
/// leaves the next HTML start reading as a closing tag, as in `- |-|\n<pre`, and the next head row
/// with a cell too many, as in `a|\n- #\n|b|\n|-|`. A line with the containers that opens none
/// clears that, and a lazy line that continues the paragraph clears it itself.
pub fn after_head_row<'a>(container: &Node, index: usize, content: &'a str) -> Option<Repair<'a>> {
    let children = container.children()?;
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
    // A block quote or list right after the paragraph opens its container on the next line,
    // once markdown-rs reads it with the paragraph's guard.
    let opened = children
        .get(index + 1)
        .filter(|next| {
            matches!(next, Node::Blockquote(_) | Node::List(_))
                && guard_repair(&children[index], next, content).is_none()
        })
        .and_then(span)
        .map(|next| next.start);
    // The paragraph's first line holds every container, unless it continues a definition.
    let held = with_definitions(&children[..index], range.clone(), content).start;
    let first = content[..held].rfind('\n').map_or(0, |newline| newline + 1);
    let (quotes, indent) = quoted_indent(&content[first..held]);
    let contained = matches!(container, Node::ListItem(_) | Node::Blockquote(_));
    lines.find_map(|line| {
        let line_end = content[line..].find('\n').map_or(content.len(), |end| line + end);
        // The line holds the paragraph's containers before the one it opens.
        if let Some(start) = opened.filter(|start| (line..=line_end).contains(start)) {
            return Some(break_before(content, line, start));
        }
        let (shared, line_indent, text) = quoted_text(&content[line..line_end], quotes);
        // Only a paragraph in a container has lazy lines, and four columns in, the list items
        // that the line still continues decide how it reads.
        if !contained || shared == quotes && line_indent >= indent || line_indent >= 4 {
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
