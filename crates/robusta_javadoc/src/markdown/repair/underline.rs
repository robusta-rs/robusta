use markdown::mdast::Node;

use super::{Repair, break_before};
use crate::markdown::{setext, span};

/// Breaks before the lines of `=` or `-` that markdown-rs reads as a setext underline after a
/// setext heading or a definition, and can panic on: those right after another such line, or
/// after lines that hold the `]:` of a definition. In order of lines, each break is settled in
/// the reading with it: kept after a setext heading or a definition, which leave no paragraph
/// open, and dropped after anything else.
pub struct Underlines<'a> {
    /// The kept breaks, then the ones not yet settled.
    breaks: Vec<Repair<'a>>,
    kept: usize,
    dropped: Vec<Repair<'a>>,
}

/// What a reading from before the latest dropped break tells of the next break.
#[derive(Clone, Copy)]
enum Reading {
    /// It reads the lines before the break as they read without the dropped breaks.
    Holds,
    /// The break follows a setext heading that the line before it makes of a paragraph.
    Keeps,
    /// The break follows a list that the line before it adds an empty item to.
    Drops,
}

impl<'a> Underlines<'a> {
    pub fn new(content: &'a str) -> Self {
        let mut breaks = Vec::new();
        let mut line = 0;
        let (mut after_marks, mut after_definition) = (false, false);
        for text in content.split('\n') {
            let underline = underline_line(text);
            if underline && (after_marks || after_definition) {
                let marks = text.trim_start_matches([' ', '\t', '>']);
                breaks.push(break_before(content, line, line + text.len() - marks.len()));
            }
            after_marks = underline;
            after_definition = (after_definition || text.contains("]:"))
                && !text.trim_matches([' ', '\t']).is_empty();
            line += text.len() + 1;
        }
        Self { breaks, kept: 0, dropped: Vec::new() }
    }

    /// The breaks to insert.
    pub fn breaks(&self) -> &[Repair<'a>] {
        &self.breaks
    }

    /// Whether a break is kept.
    pub fn any_kept(&self) -> bool {
        self.kept > 0
    }

    /// Settle the breaks in order in the reading `root`. The ones that follow anything but a
    /// setext heading or a definition, or that share their offset with one of `repairs`, are
    /// dropped. Return whether one was, which changes how the lines after it read.
    pub fn settle(&mut self, root: &Node, content: &str, repairs: &[Repair<'_>]) -> bool {
        let mut pending = self.breaks.split_off(self.kept).into_iter().peekable();
        let mut reading = Some(Reading::Holds);
        let mut dropped = false;
        // Settle on while `root` still tells how the lines before the next break read.
        while let Some(current) = reading
            && let Some(repair) = pending.next()
        {
            let at = repair.0;
            let place = Place::of(root, at);
            let repaired = repairs.iter().any(|repair| repair.0 == at);
            let keep = !repaired
                && match current {
                    Reading::Holds => {
                        place.as_ref().is_some_and(|place| place.follows_no_paragraph(content))
                    }
                    Reading::Keeps => true,
                    Reading::Drops => false,
                };
            if keep {
                self.breaks.push(repair);
                reading = Some(Reading::Holds);
            } else {
                self.dropped.push(repair);
                dropped = true;
                let next = pending.peek().map(|repair| repair.0);
                reading = place
                    .filter(|_| !repaired)
                    .and_then(|place| place.after_drop(next, content, current));
            }
        }
        self.kept = self.breaks.len();
        self.breaks.extend(pending);
        dropped
    }

    /// Settle every break again, after a repair or a tab changed how the lines read.
    pub fn unsettle(&mut self) {
        self.breaks.append(&mut self.dropped);
        self.breaks.sort_unstable();
        self.kept = 0;
    }
}

/// Whether `text`, after its quote markers and indentation, is a line of `=` or `-`, as a setext
/// underline is.
pub fn underline_line(text: &str) -> bool {
    let sequence = text.trim_start_matches([' ', '\t', '>']).trim_end_matches([' ', '\t']);
    !sequence.is_empty()
        && (sequence.bytes().all(|byte| byte == b'=') || sequence.bytes().all(|byte| byte == b'-'))
}

/// The blocks that hold the break a repair inserted, with its index among them, or with the
/// index of the block that holds the break as its text.
struct Place<'n> {
    blocks: &'n [Node],
    index: usize,
}

impl<'n> Place<'n> {
    /// The place of the break inserted at `at` in `node`.
    fn of(node: &'n Node, at: usize) -> Option<Self> {
        let blocks = node.children()?;
        let first = blocks.partition_point(|block| span(block).is_some_and(|range| range.end < at));
        for (index, block) in blocks.iter().enumerate().skip(first) {
            let Some(range) = span(block) else { continue };
            if range.start > at {
                break;
            }
            if range.is_empty() && range.start == at {
                return Some(Self { blocks, index });
            }
            if range.contains(&at) {
                let container =
                    matches!(block, Node::Blockquote(_) | Node::List(_) | Node::ListItem(_));
                return container
                    .then(|| Self::of(block, at))
                    .flatten()
                    .or(Some(Self { blocks, index }));
            }
        }
        None
    }

    /// Whether the break follows a setext heading or a definition.
    fn follows_no_paragraph(&self, content: &str) -> bool {
        let Self { blocks, index } = *self;
        inserted_break(&blocks[index])
            && index > 0
            && (setext(&blocks[index - 1], content)
                || matches!(blocks[index - 1], Node::Definition(_)))
    }

    /// What the reading that holds this break, which told `current` of it, tells once the break
    /// is dropped of the next break, at `next`. Where the dropped break is code or paragraph
    /// text, or follows a thematic break, the line after it reads as before. That line makes a
    /// paragraph ending on the line before the break a setext heading, and a lone list marker
    /// adds an empty item to a list before it, which the next break follows when it ends the line.
    fn after_drop(&self, next: Option<usize>, content: &str, current: Reading) -> Option<Reading> {
        let Self { blocks, index } = *self;
        let block = &blocks[index];
        if !inserted_break(block) {
            return (matches!(current, Reading::Holds)
                && matches!(block, Node::Code(_) | Node::Paragraph(_)))
            .then_some(Reading::Holds);
        }
        let before = &blocks[index.checked_sub(1)?];
        let at = span(block)?.start;
        let line = at + 1;
        let ends_line = next.is_some_and(|next| {
            content[line..].find('\n').is_some_and(|end| line + end == next)
                && blocks.get(index + 2).is_some_and(|block| {
                    inserted_break(block) && span(block).is_some_and(|range| range.start == next)
                })
        });
        match (current, before) {
            (Reading::Holds, Node::ThematicBreak(_)) => Some(Reading::Holds),
            (Reading::Holds, Node::Paragraph(_)) => (ends_line
                && span(before).is_some_and(|range| !content[range.end..at].contains('\n')))
            .then_some(Reading::Keeps),
            (Reading::Holds | Reading::Drops, _) => {
                (ends_line && empty_item_last(before) && empty_item_last(&blocks[index + 1]))
                    .then_some(Reading::Drops)
            }
            (Reading::Keeps, _) => None,
        }
    }
}

/// Whether `block` is a thematic break that a repair inserted, which spans no source text.
fn inserted_break(block: &Node) -> bool {
    matches!(block, Node::ThematicBreak(_)) && span(block).is_some_and(|range| range.is_empty())
}

/// Whether `block` is a list whose last item is empty.
fn empty_item_last(block: &Node) -> bool {
    let Node::List(list) = block else { return false };
    list.children.last().and_then(Node::children).is_some_and(Vec::is_empty)
}
