use std::{iter, ops::Range};

use robusta_commonmark_java::node::{FencedCodeBlock, IndentedCodeBlock, Node};
use robusta_javadoc::markdown::{columns, continuation_prefix};

use super::super::embedded::code_lines;
use super::{Edit, Normalizer, Scope};

/// A fence of more backticks than any run inside the code `literal`.
fn fence(literal: &str) -> String {
    let run = literal.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
    "`".repeat(run.max(2) + 1)
}

/// The text of `source`, a line of the comment, that is on the line `literal` of indented code,
/// after the spaces that `literal` holds for the rest of a tab the block's indentation ends in.
fn code_text<'a>(literal: &str, source: &'a str) -> (usize, &'a str) {
    iter::zip(literal.char_indices().rev(), source.char_indices().rev())
        // The parser reads `\0` as another character.
        .take_while(|((_, read), (_, written))| read == written || *written == '\0')
        .last()
        .map_or((literal.len(), ""), |((spaces, _), (start, _))| (spaces, &source[start..]))
}

impl<'a> Normalizer<'_, 'a> {
    /// Whether `node` is a code block without a tag in it or on its last line. A block with one is
    /// code only because the tag is replaced, and stays as written.
    pub(super) fn is_code(&self, node: &Node<'a>) -> bool {
        (node.as_fenced_code_block().is_some() || node.as_indented_code_block().is_some())
            && self.tree.span(node).is_some_and(|range| {
                self.source[range.clone()] == self.content[range.clone()]
                    && !self.source[range.end..].starts_with('{')
            })
    }

    /// Replace both fences, or close a block that runs to its container's end.
    pub(super) fn fenced_code(
        &mut self,
        node: &Node<'a>,
        code: &FencedCodeBlock<'a>,
        range: Range<usize>,
    ) {
        let Some(opening) = self.opening_fence(code, &range) else {
            return;
        };
        let fence = fence(code.get_literal());
        let closing = if let Some(length) = code.get_closing_fence_length() {
            let end = self.content[..range.end].trim_end_matches([' ', '\t']).len();
            Edit::new(end - length..end, fence.clone())
        } else {
            let prefix = self.continuation_prefix(range.start);
            let mut closing = format!("\n{prefix}{fence}");
            // A blank line at the end of the code also separates its list item from the next one,
            // which keeps the list loose.
            if code.get_literal().lines().next_back().is_some_and(|line| line.trim().is_empty())
                && node.get_next().is_none()
                && node
                    .get_parent()
                    .is_some_and(|item| item.as_list_item().is_some() && item.get_next().is_some())
            {
                closing.push('\n');
                closing.push_str(prefix.trim_end());
            }
            Edit::new(range.end..range.end, closing)
        };
        self.push(vec![Edit::new(opening, fence), closing]);
    }

    /// The opening fence of the fenced code at `range`, or `None` when its info string holds a
    /// backtick, which a backtick fence cannot.
    fn opening_fence(
        &self,
        code: &FencedCodeBlock<'a>,
        range: &Range<usize>,
    ) -> Option<Range<usize>> {
        let opening = range.start..range.start + code.get_opening_fence_length()?;
        let info = self.content[opening.end..range.end].split('\n').next().unwrap_or_default();
        (!info.contains('`')).then_some(opening)
    }

    /// Whether `node` is fenced code that runs to its container's end and gets a closing fence.
    pub(super) fn closes_fence(&self, node: &Node<'a>) -> bool {
        self.is_code(node)
            && node.as_fenced_code_block().is_some_and(|code| {
                code.get_closing_fence_length().is_none()
                    && self
                        .tree
                        .span(node)
                        .is_some_and(|range| self.opening_fence(code, &range).is_some())
            })
    }

    /// Fence indented code, whose first line starts at `range`.
    pub(super) fn indented_code(
        &mut self,
        node: &Node<'a>,
        code: &IndentedCodeBlock<'a>,
        range: Range<usize>,
        scope: Scope,
    ) {
        let content = self.content;
        let lines = code
            .get_literal()
            .lines()
            .zip(content[range.clone()].split('\n'))
            .map(|(literal, source)| code_text(literal, source))
            .collect::<Vec<_>>();
        let Some((spaces, first)) = lines.first() else {
            return;
        };
        // The container's content can start inside the tab at the start of the range.
        let line_start = content[..range.start].rfind('\n').map_or(0, |newline| newline + 1);
        let line_end =
            content[range.start..].find('\n').map_or(content.len(), |end| range.start + end);
        let padding = columns(&content[line_start..line_end - first.len()])
            - spaces
            - 4
            - columns(&content[line_start..range.start]);
        let padding = " ".repeat(padding);
        let value = lines
            .iter()
            .map(|(spaces, text)| format!("{:spaces$}{text}", ""))
            .collect::<Vec<_>>()
            .join("\n");
        let prefix = format!("{}{padding}", self.continuation_prefix(range.start));
        let fence = fence(&value);
        let mut text = format!("{padding}{fence}{}\n{prefix}{fence}", code_lines(&value, &prefix));
        let mut end = range.end;
        // Blank lines after indented code keep its list tight, but after a fence they do not.
        if !scope.loose
            && node.get_parent().is_some_and(|parent| parent.as_list_item().is_some())
            && let Some(next) = node.get_next().and_then(|next| self.tree.span(next))
            && let Some(newline) = content[end..next.start].rfind('\n')
        {
            end += newline + 1;
            text.push('\n');
        }
        self.push(vec![Edit::new(range.start..end, text)]);
    }

    /// Put a blank line between `previous` and the block after it, `next`, where either is a
    /// code block.
    pub(super) fn separate_code(&mut self, previous: &Node<'a>, next: &Node<'a>) {
        if !self.is_code(previous) && !self.is_code(next) {
            return;
        }
        let (Some(previous), Some(next)) = (self.tree.span(previous), self.tree.span(next)) else {
            return;
        };
        let gap = &self.content[previous.end..next.start];
        if gap.matches('\n').count() != 1 {
            return;
        }
        let line_start = previous.end + 1;
        // Inside a quote, the blank line keeps its markers.
        let prefix = self.continuation_prefix(next.start);
        self.push(vec![Edit::new(line_start..line_start, format!("{}\n", prefix.trim_end()))]);
    }

    /// The prefix that lines generated inside the block at `start` continue, after the list
    /// edits on its line: a shorter marker moves the item's content to an earlier column.
    fn continuation_prefix(&self, start: usize) -> String {
        let line_start = self.content[..start].rfind('\n').map_or(0, |newline| newline + 1);
        let mut edits = self
            .lists
            .iter()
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
}
