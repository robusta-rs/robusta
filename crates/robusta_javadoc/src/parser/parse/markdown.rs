use crate::parser::utils::run_len;

use super::Parser;

/// The block that the next line can continue.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum OpenBlock {
    None,
    Paragraph,
    /// A block quote, whose text is read as one paragraph.
    Quote,
    Fence {
        marker: char,
        length: usize,
    },
}

/// What the marker at the start of a line starts.
#[derive(Clone, Copy)]
pub(super) enum Marker {
    /// A heading, its underline, or a thematic break.
    Line,
    Fence {
        marker: char,
        length: usize,
    },
    /// A list item, whose text starts after this many bytes.
    Item(usize),
    Quote,
}

impl Parser<'_> {
    /// End the open fence at the line of `text`, which is indented to `column`, when the line
    /// closes it or is outside its list item. A closing fence returns its length.
    pub(super) fn closing_fence(&mut self, text: &str, column: usize) -> Option<usize> {
        let OpenBlock::Fence { marker, length } = self.block else { return None };
        let closing = run_len(text, marker);
        let outside = !text.is_empty() && column < self.item_column();
        if outside || closing >= length {
            self.block = OpenBlock::None;
        }
        (!outside && closing >= length).then_some(closing)
    }

    /// Open the blocks that start on the line of `text`, which is indented to `column`, and return
    /// whether the line is code, which only Markdown has.
    pub(super) fn is_code(&mut self, mut text: &str, mut column: usize) -> bool {
        if !self.is_markdown() {
            return false;
        }
        if matches!(self.block, OpenBlock::Fence { .. }) {
            return true;
        }
        if text.is_empty() {
            self.block = OpenBlock::None;
            return false;
        }
        let continues = self.block != OpenBlock::None;
        if continues && !self.starts_block(text) {
            return false;
        }
        while self.items.pop_if(|item| column < *item).is_some() {}
        if !continues && column >= self.item_column() + 4 {
            return true;
        }
        loop {
            self.block = match block_marker(text) {
                Some(Marker::Item(width)) => {
                    text = &text[width..];
                    column += width;
                    self.items.push(column);
                    continue;
                }
                Some(Marker::Fence { marker, length }) => OpenBlock::Fence { marker, length },
                Some(Marker::Line) => OpenBlock::None,
                Some(Marker::Quote) if text[1..].trim().is_empty() => OpenBlock::None,
                Some(Marker::Quote) => OpenBlock::Quote,
                None => OpenBlock::Paragraph,
            };
            return matches!(self.block, OpenBlock::Fence { .. });
        }
    }

    /// Whether the line of `text` starts a block, and so ends the paragraph before it.
    fn starts_block(&self, text: &str) -> bool {
        match block_marker(text) {
            Some(Marker::Quote) => self.block != OpenBlock::Quote || text[1..].trim().is_empty(),
            marker => marker.is_some() || text.is_empty(),
        }
    }

    /// Step over a code span, or over its backticks when none after them close it.
    pub(super) fn code_span(&mut self) {
        let start = self.position;
        let length = run_len(self.rest(), '`');
        self.position += length;
        let mut end = self.position;
        while let Some(offset) = self.content[end..].find(['`', '\n']) {
            end += offset;
            let run = run_len(&self.content[end..], '`');
            if run == 0 {
                end += 1;
                let text = self.line_at(end).trim_start_matches([' ', '\t']);
                if run_len(text, '`') != length && self.starts_block(text) {
                    return;
                }
            }
            end += run;
            if run == length {
                self.parts.code.push(start..end);
                self.position = end;
                return;
            }
        }
    }

    /// The column where the text of the innermost open list item starts.
    pub(super) fn item_column(&self) -> usize {
        self.items.last().copied().unwrap_or(0)
    }
}

/// The marker at the start of `text`, a line without its indentation.
pub(super) fn block_marker(text: &str) -> Option<Marker> {
    let first = text.chars().next()?;
    let length = run_len(text, first);
    let after = &text[length..];
    let ends_marker = |rest: &str| rest.is_empty() || rest.starts_with([' ', '\t']);
    match first {
        '>' => return Some(Marker::Quote),
        '`' | '~' if length >= 3 && !(first == '`' && after.contains('`')) => {
            return Some(Marker::Fence { marker: first, length });
        }
        '#' if length <= 6 && ends_marker(after) => return Some(Marker::Line),
        '=' | '-' if after.trim().is_empty() => return Some(Marker::Line),
        '-' | '*' | '_'
            if text.chars().all(|ch| ch == first || matches!(ch, ' ' | '\t'))
                && text.matches(first).count() >= 3 =>
        {
            return Some(Marker::Line);
        }
        _ => {}
    }
    let marker = if matches!(first, '-' | '*' | '+') {
        1
    } else {
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        ((1..=9).contains(&digits) && text[digits..].starts_with(['.', ')']))
            .then_some(digits + 1)?
    };
    let item = text[marker..].trim_start_matches([' ', '\t']);
    (ends_marker(&text[marker..]) && !item.is_empty())
        .then(|| Marker::Item(text.len() - item.len()))
}
