use std::ops::Range;

use cow_utils::CowUtils;
use robusta_syntax::identifier::is_horizontal_whitespace_char;

use crate::parser::{
    javadoc_tag::{Tag, TagForm},
    utils::{balanced_inline_end, reference_len, starts_reference, type_parameter_len},
};

use super::Parser;

impl Parser<'_> {
    /// Read an inline tag, and return whether it is closed. One that is not runs to the end.
    pub(super) fn inline_tag(&mut self) -> bool {
        let start = self.position;
        let index = self.parts.tags.len();
        let name = start + 2..start + 2 + self.tag_name_len();
        self.position = name.end;
        let closed = match &self.content[name.clone()] {
            // The tags that hold Markdown. The braces in the text of another only have to balance.
            name @ ("index" | "link" | "linkplain" | "return" | "summary") => {
                self.tag_text(self.content.len() - self.rest().trim_start().len());
                self.subject(name);
                self.text(TagForm::Inline)
            }
            _ => balanced_inline_end(self.content, start)
                .inspect(|end| self.position = *end)
                .is_some(),
        };
        if !closed {
            self.position = self.content.len();
            self.parts.tags.truncate(index);
        }
        let body_end = self.position - usize::from(closed);
        let text = &self.content[name.start..body_end];
        let tag = parse_tag(TagForm::Inline, text, start..self.position);
        let tag = Tag { closed, ..tag };
        if self.rest().trim_start_matches(is_horizontal_whitespace_char).starts_with('@')
            && self.content[self.inline_text_end(&tag)..self.position]
                .contains(|ch: char| ch.is_ascii_whitespace())
        {
            self.parts.whole_tags.push(tag.range());
        }
        self.parts.tags.insert(index, tag);
        closed
    }

    /// The end of the text of the closed inline `tag`, after which a line break makes javadoc read
    /// the text after the tag as the start of a line.
    pub(super) fn inline_text_end(&self, tag: &Tag) -> usize {
        let Range { start, end } = tag.range();
        // White space before the `}` is text in the tags that hold inline tags, and the name of a
        // system property is not text.
        match tag.name() {
            "link" | "linkplain" | "return" | "summary" => end,
            "systemProperty" => start,
            _ => self.content[..end - 1].trim_ascii_end().len(),
        }
    }

    /// Step over what the inline tag `name` names, up to a brace in it: the reference of a link, whose
    /// brackets can hold white space, or the term of an index. It holds no HTML or code.
    fn subject(&mut self, name: &str) {
        let text = self.rest();
        let text = &text[..text.find(['{', '}']).unwrap_or(text.len())];
        self.position += match name {
            "index" => text.find(|ch: char| ch.is_ascii_whitespace()).unwrap_or(text.len()),
            "link" | "linkplain" => reference_len(text).unwrap_or(text.len()),
            _ => 0,
        };
    }

    /// The length of the name of the inline tag at the position, zero when there is none.
    pub(super) fn tag_name_len(&self) -> usize {
        let name = self.rest().strip_prefix("{@").unwrap_or_default();
        if !name.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
            return 0;
        }
        name.find(|ch| !tag_name_character(ch)).unwrap_or(name.len())
    }
}

/// The block tag at `start` with all the `text` after its `@`, as a reference can be on several
/// lines.
pub(super) fn parse_block_tag(text: &str, start: usize) -> Tag {
    let tag = parse_tag(TagForm::Block, text, start..start);
    Tag { range: start..start + 1 + tag.name.len(), ..tag }
}

/// The closed tag at `range` with the `text` after its `@`, whose name can be empty.
fn parse_tag(form: TagForm, text: &str, range: Range<usize>) -> Tag {
    let name_end = text.find(|ch| !tag_name_character(ch)).unwrap_or(text.len());
    let name = &text[..name_end];
    let body = text[name_end..].trim_start();
    let referenced_name = match name.cow_to_ascii_lowercase().as_ref() {
        "see" if !starts_reference(body) => None,
        "link" | "linkplain" | "value" | "see" | "throws" | "exception" => {
            reference_len(body).filter(|len| *len > 0).map(|len| &body[..len])
        }
        "param" => parameter_name(body),
        _ => None,
    };
    let referenced_name = referenced_name.map(str::to_string);
    Tag { form, name: name.to_string(), referenced_name, range, closed: true }
}

fn parameter_name(body: &str) -> Option<&str> {
    let body = body.trim_start();
    if let Some(len) = type_parameter_len(body) {
        return Some(&body[1..len - 1]);
    }
    let end = body.find(char::is_whitespace).unwrap_or(body.len());
    (end > 0).then_some(&body[..end])
}

pub fn tag_name_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn param_subject_strips_type_parameter_brackets() {
        assert_eq!(parameter_name("<T> the element type"), Some("T"));
        assert_eq!(parameter_name("value the value"), Some("value"));
    }
}
