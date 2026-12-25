use std::{iter, ops::Range};

use robusta_commonmark_java::node::Node;
use robusta_javadoc::markdown::{children, columns, next_column};

use super::{Edit, Normalizer, Scope, capitalize_first};

/// The largest number CommonMark reads as an ordered list marker.
const MAXIMUM_ORDERED_LIST_MARKER: usize = 999_999_999;

impl<'a> Normalizer<'_, 'a> {
    /// Mark bullets with `-` and numbers with `.`, renumber from the first
    /// number, and put a blank line between a paragraph and the list after it.
    /// Adjacent lists of the same kind alternate with `*` and `)`, and also get
    /// a blank line between them.
    pub(super) fn list(&mut self, node: &Node<'a>, scope: Scope) -> Scope {
        if scope.reindented {
            return scope;
        }
        let Some(range) = self.tree.span(node) else {
            return scope;
        };
        let content = self.content;
        let ordered = node.as_ordered_list();
        // A blank line at the end of an open fence only separates the list if the fence stays open.
        let line_start = content[..range.start].rfind('\n').and_then(|newline| {
            let before = node.get_previous()?;
            let previous_start = content[..newline].rfind('\n').map_or(0, |newline| newline + 1);
            let blank = content[previous_start..newline].trim().is_empty()
                && !self.closes_fence(last_descendant(before));
            (!blank).then_some(newline + 1)
        });
        let interrupts = line_start.is_some()
            && node.get_previous().is_some_and(|before| before.as_paragraph().is_some());
        // A different marker is what separates adjacent lists of the same kind.
        let same_kind = iter::successors(node.get_previous(), |before| before.get_previous())
            .take_while(|before| {
                before.as_list_block().is_some()
                    && before.as_ordered_list().is_some() == ordered.is_some()
            })
            .count();
        let (bullet, delimiter) = if same_kind % 2 == 1 { ("*", ")") } else { ("-", ".") };
        let mut group = Vec::new();
        let mut numbers = Vec::new();
        let mut renumber = true;
        for (index, item) in children(node).enumerate() {
            let Some(item_range) = self.tree.span(item) else {
                return scope;
            };
            // An item starts at its indentation, before the marker.
            let indented = &content[item_range.start..];
            let start =
                item_range.start + indented.len() - indented.trim_start_matches([' ', '\t']).len();
            let marker = &content[start..];
            if let Some(list) = ordered {
                let digits = marker.bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 {
                    renumber = false;
                } else {
                    if !marker[digits..].starts_with(delimiter) {
                        group.push(Edit::new(start + digits..start + digits + 1, delimiter));
                    }
                    let number = (list.get_marker_start_number().unwrap_or(1) + index)
                        .min(MAXIMUM_ORDERED_LIST_MARKER)
                        .to_string();
                    if number.len() != digits {
                        numbers.extend(self.item_indentation(
                            item_range,
                            start..start + digits,
                            number.len(),
                        ));
                    }
                    numbers.push(Edit::new(start..start + digits, number));
                }
            } else if marker.starts_with(['-', '*', '+']) && !marker.starts_with(bullet) {
                group.push(Edit::new(start..start + 1, bullet));
            }
            if self.capitalize {
                self.capitalize_item(item);
            }
        }
        let reindented = renumber
            && numbers.iter().any(|edit| {
                self.content[edit.range.clone()].bytes().all(|byte| matches!(byte, b' ' | b'\t'))
            });
        if renumber {
            group.append(&mut numbers);
        }
        group.retain(|edit| self.content[edit.range.clone()] != *edit.text);
        self.lists.extend(group);

        if scope.root
            && (interrupts || same_kind > 0)
            && let Some(line_start) = line_start
        {
            self.push(vec![Edit::new(line_start..line_start, "\n")]);
        }
        Scope { reindented, ..scope }
    }

    fn capitalize_item(&mut self, item: &Node<'a>) {
        let Some(range) = item
            .get_first_child()
            .filter(|child| child.as_paragraph().is_some())
            .and_then(Node::get_first_child)
            .filter(|child| child.as_text().is_some())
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
            self.capitals.push(Edit::new(range.start..range.start + 1, first.to_string()));
        }
    }

    /// Move the item's continuation prefix by the change in marker width.
    fn item_indentation(
        &self,
        range: Range<usize>,
        marker: Range<usize>,
        width: usize,
    ) -> Vec<Edit> {
        let digits = marker.len();
        let start = marker.start;
        let line_start = self.content[..start].rfind('\n').map_or(0, |newline| newline + 1);
        let column = columns(&self.content[line_start..start]);
        let after = column + digits + 1;
        let padding = self.content[marker.end + 1..]
            .bytes()
            .take_while(|byte| matches!(byte, b' ' | b'\t'))
            .fold(after, next_column)
            - after;
        let padding = if padding > 4 { 1 } else { padding.max(1) };
        let end_column = after + padding;
        let mut edits = Vec::new();
        let mut offset = range.start;
        for (index, line) in self.content[range].split('\n').enumerate() {
            if index > 0
                && let Some((range, extra)) = indentation(line, column..end_column)
            {
                let spaces = end_column - column + width - digits + extra;
                edits.push(Edit::new(offset + range.start..offset + range.end, " ".repeat(spaces)));
            }
            offset += line.len() + 1;
        }
        edits
    }
}

/// The last node in `node`, through the last child of each.
fn last_descendant<'a>(node: &'a Node<'a>) -> &'a Node<'a> {
    node.get_last_child().map_or(node, last_descendant)
}

/// The whitespace spanning these columns, including partial tabs at either edge.
fn indentation(line: &str, columns: Range<usize>) -> Option<(Range<usize>, usize)> {
    let mut column = 0;
    let mut start = None;
    for (index, byte) in line.bytes().enumerate() {
        if !(matches!(byte, b' ' | b'\t') || byte == b'>' && column < columns.start) {
            return None;
        }
        let next = next_column(column, byte);
        if start.is_none() && next > columns.start {
            start = Some((index, columns.start - column));
        }
        if next >= columns.end {
            let (start, before) = start?;
            return Some((start..index + 1, before + next - columns.end));
        }
        column = next;
    }
    None
}
