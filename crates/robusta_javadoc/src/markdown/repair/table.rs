use markdown::mdast::Node;

use super::{Repair, break_before};
use crate::markdown::span;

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
