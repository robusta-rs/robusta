use std::ops::Range;

use markdown::mdast::{Code, Node};
use robusta_javadoc::markdown::{
    IndentedCode, block_end, closing_fence, continuation_prefix, span,
};

use super::super::embedded::code_lines;
use super::{Edit, Normalizer};

fn indented_edit(code: &IndentedCode, prefix: &str, fence: &str) -> Edit {
    let mut text = format!("{}{fence}", " ".repeat(code.padding));
    text.push_str(&code_lines(&code.value, prefix));
    text.push('\n');
    text.push_str(prefix);
    text.push_str(fence);
    if code.newline {
        text.push('\n');
    }
    Edit::new(code.range.clone(), text)
}

/// The length of the opening fence of the fenced code `source`, or `None` when its info string
/// holds a backtick, which a backtick fence cannot.
fn opening_fence(source: &str) -> Option<usize> {
    let marker = source.as_bytes()[0];
    let first_line = source.split('\n').next().unwrap_or_default();
    let opening = first_line.bytes().take_while(|byte| *byte == marker).count();
    (!first_line[opening..].contains('`')).then_some(opening)
}

impl Normalizer<'_> {
    /// Fence every code block with more backticks than any run inside it.
    pub(super) fn code_block(&mut self, code: &Code, range: Range<usize>) {
        let run = code.value.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(run.max(2) + 1);
        let prefix = self.continuation_prefix(range.start);
        let group = match self.content.as_bytes()[range.start] {
            b'`' | b'~' => self.fenced_code(range, &prefix, fence),
            b' ' | b'\t' => IndentedCode::new(
                self.content,
                range,
                code.position.as_ref().map_or(0, |p| p.start.column - 1),
            )
            .map(|code| {
                let prefix = format!("{prefix}{}", " ".repeat(code.padding));
                vec![indented_edit(&code, &prefix, &fence)]
            }),
            _ => None,
        };
        if let Some(group) = group {
            self.push(group);
        }
    }

    /// Put a blank line between `previous` and the block after it, `next`, where either is a
    /// code block.
    pub(super) fn separate_code(&mut self, previous: &Node, next: &Node) {
        if !matches!(previous, Node::Code(_)) && !matches!(next, Node::Code(_)) {
            return;
        }
        let (Some(previous), Some(next)) = (span(previous), span(next)) else {
            return;
        };
        let gap = &self.content[previous.end..next.start];
        let line_start = match gap.find('\n') {
            Some(newline) if gap.matches('\n').count() == 1 => previous.end + newline + 1,
            // Indented code in a tight item runs to the next block's line, and its fence drops
            // the blank lines it took.
            None if self.content[..previous.end].ends_with('\n') => previous.end,
            _ => return,
        };
        // Inside a quote, the blank line keeps its markers.
        let prefix = self.continuation_prefix(next.start);
        self.push(vec![Edit::new(line_start..line_start, format!("{}\n", prefix.trim_end()))]);
    }

    /// The prefix that lines generated inside the block at `start` continue, after the list
    /// edits on its line: a shorter marker moves the item's content to an earlier column. A
    /// list with an edit in a protected range keeps its markers.
    fn continuation_prefix(&self, start: usize) -> String {
        let line_start = self.content[..start].rfind('\n').map_or(0, |newline| newline + 1);
        let mut edits = self
            .lists
            .iter()
            .filter(|group| group.iter().all(|edit| edit.outside(self.protected)))
            .flatten()
            .filter(|edit| line_start <= edit.range.start && edit.range.end <= start)
            .collect::<Vec<_>>();
        edits.sort_by_key(|edit| edit.range.start);
        let mut line = String::new();
        let mut cursor = line_start;
        for edit in edits {
            line.push_str(&self.content[cursor..edit.range.start]);
            line.push_str(&edit.text);
            cursor = edit.range.end;
        }
        line.push_str(&self.content[cursor..start]);
        let end = line.len();
        let line_end =
            self.content[start..].find('\n').map_or(self.content.len(), |newline| start + newline);
        line.push_str(&self.content[start..line_end]);
        continuation_prefix(&line, end)
    }

    /// Whether the code at `range` is fenced code that runs to its container's end and gets a
    /// closing fence.
    pub(super) fn closes_fence(&self, range: &Range<usize>) -> bool {
        self.content[range.start..].starts_with(['`', '~'])
            && opening_fence(&self.content[range.clone()]).is_some()
            && closing_fence(self.content, range).is_none()
    }

    /// Replace both fences, or close a block that runs to the end.
    fn fenced_code(&self, range: Range<usize>, prefix: &str, fence: String) -> Option<Vec<Edit>> {
        let opening = opening_fence(&self.content[range.clone()])?;
        let mut group = vec![Edit::new(range.start..range.start + opening, fence.clone())];
        let end = block_end(self.content, &range);
        group.push(match closing_fence(self.content, &range) {
            Some(closing) => Edit::new(closing, fence),
            None => Edit::new(end..end, format!("\n{prefix}{fence}")),
        });
        Some(group)
    }
}
