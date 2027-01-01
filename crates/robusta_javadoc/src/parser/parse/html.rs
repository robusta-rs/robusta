use std::ops::Range;

use crate::{
    html::{MalformedTag, block_tag_at, markup_declaration, read_tag, starts_preformatted},
    parser::javadoc_tag::{Tag, TagForm},
};

use super::Parser;

impl<'a> Parser<'a> {
    /// Step over an HTML comment, a document type, or a CDATA section, and return whether there is
    /// one.
    pub(super) fn markup_declaration(&mut self, form: TagForm) -> bool {
        let start = self.position;
        let Some((opening, closing)) = markup_declaration(self.rest()) else {
            return false;
        };
        let text = &self.rest()[opening..];
        let length = match text.find(closing) {
            Some(length) => length + closing.len(),
            // An unclosed CDATA section runs to the end, over every block tag put after it.
            None if closing == "]]>" => {
                self.parts.has_unclosed_html = true;
                text.len()
            }
            None => {
                self.parts.has_unclosed_html |= self.block_tags_before(start).contains(closing);
                return false;
            }
        };
        self.position += opening + length;
        self.parts.markup_declarations.push(start..self.position);
        // javadoc reads the text after one with a line break as the start of a line.
        if self.content[start..self.position].contains('\n') {
            self.line(form);
        }
        true
    }

    /// The block tags before `end`, which another order could put after it.
    fn block_tags_before(&self, end: usize) -> &'a str {
        let first = self.parts.tags.iter().find(|tag| tag.form() == TagForm::Block);
        &self.content[first.map_or(end, |tag| tag.range().start)..end]
    }

    /// Step over an HTML tag, reading the inline tags in its attribute values, and return whether
    /// there is one.
    pub(super) fn html_tag(&mut self, form: TagForm) -> bool {
        let start = self.position;
        let index = self.parts.tags.len();
        let (values, length) = match read_tag(self.rest()) {
            Ok(tag) => tag,
            Err(MalformedTag { end, is_unclosed }) => {
                let end = start + end;
                self.malformed_end = self.malformed_end.max(end);
                if is_unclosed {
                    // A missing value could be any text, and only the same quote closes one.
                    let quote = self.content[end..].chars().next();
                    let before = self.block_tags_before(start);
                    self.parts.has_unclosed_html |=
                        quote.map_or(!before.is_empty(), |quote| before.contains(quote));
                }
                return false;
            }
        };
        let tag = start..start + length;
        for value in &values {
            let value = start + value.start..start + value.end;
            // Before the values in its inline tags, which start after it.
            self.parts.attribute_values.push(value.clone());
            self.position = self.position.max(value.start);
            while let Some(text) = self.content.get(self.position..value.end)
                && let Some(offset) = text.find("{@")
            {
                self.position += offset;
                if self.tag_name_len() == 0 {
                    self.position += 1;
                } else {
                    self.inline_tag();
                }
            }
        }
        if self.position > tag.end {
            return true;
        }
        self.position = tag.end;
        if self.rest().trim_start_matches([' ', '\t']).starts_with('@') {
            let inline_tags = &self.parts.tags[index..];
            let end = self.html_tag_end(&tag, &values, inline_tags);
            let starts_line = end.contains('\n');
            // The lines of a block tag are joined and do not wrap, except around a literal.
            let wraps = block_tag_at(self.content, start).is_none()
                || inline_tags.iter().any(Tag::is_literal);
            let is_whole =
                starts_line || wraps && end.contains(|ch: char| ch.is_ascii_whitespace());
            // A `<pre>` or `<table>` is kept as written with its content.
            if is_whole && !starts_preformatted(&self.content[start..]) {
                self.parts.whole_tags.push(tag);
            }
            if starts_line {
                self.line(form);
            }
        }
        true
    }

    /// The end of the HTML `tag` in which a line break makes javadoc read the text after the tag as
    /// the start of a line: what follows the last opening quote, entity, brace, and text of an
    /// inline tag.
    fn html_tag_end(
        &self,
        tag: &Range<usize>,
        values: &[Range<usize>],
        inline_tags: &[Tag],
    ) -> &'a str {
        let text = &self.content[tag.clone()];
        let brace_or_entity = text.rfind(['&', '{']).map(|offset| offset + 1);
        let quote = values.iter().rfind(|value| text[value.start..].starts_with(['"', '\'']));
        let inline_text = inline_tags.iter().map(|inline| self.inline_text_end(inline) - tag.start);
        let start = inline_text.chain(brace_or_entity).chain(quote.map(|value| value.start + 1));
        &text[start.max().unwrap_or(0)..]
    }
}
