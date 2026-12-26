use std::ops::Range;

use cow_utils::CowUtils;
use robusta_syntax::identifier::{
    identifier_part, is_horizontal_whitespace_char, is_identifier_start,
};

/// Whether a tag uses `@name` at a line boundary or `{@name ...}` inline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TagForm {
    Block,
    Inline,
}

/// A parsed Javadoc tag and the name-like subject it documents or references.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tag {
    form: TagForm,
    name: String,
    referenced_name: Option<String>,
    range: Range<usize>,
    closed: bool,
}

impl Tag {
    /// The closed tag at `range` with the `text` after its `@`, whose name can be empty.
    pub(super) fn parse(form: TagForm, text: &str, range: Range<usize>) -> Self {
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
        Self { form, name: name.to_string(), referenced_name, range, closed: true }
    }

    /// The block tag at `start` with all the `text` after its `@`, as a reference can be on several
    /// lines.
    pub(super) fn block(text: &str, start: usize) -> Self {
        let tag = Self::parse(TagForm::Block, text, start..start);
        Self { range: start..start + 1 + tag.name.len(), ..tag }
    }

    #[must_use]
    pub(super) fn with_closed(self, closed: bool) -> Self {
        Self { closed, ..self }
    }

    pub fn form(&self) -> TagForm {
        self.form
    }

    /// Where the tag is in the comment content: an inline tag with its
    /// braces, or a block tag's `@name`.
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn referenced_name(&self) -> Option<&str> {
        self.referenced_name.as_deref()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    /// Whether this is an inline tag whose text is kept as written: a literal, or an unclosed tag.
    pub(crate) fn is_literal(&self) -> bool {
        self.form == TagForm::Inline
            && (!self.closed
                || ["code", "literal", "snippet"]
                    .iter()
                    .any(|name| self.name.eq_ignore_ascii_case(name)))
    }

    /// Whether javadoc renders an inline tag as a block: a snippet, or an unclosed tag, which is
    /// an error.
    pub(crate) fn is_block(&self) -> bool {
        !self.closed || self.name == "snippet"
    }
}

/// Where the description of the block `tag` of a Markdown comment starts in its `content`.
///
/// javadoc reads the description as Markdown of its own, without the name of the tag and what the
/// tag names, such as the parameter of `@param`. After most tags it keeps the indentation of a
/// description that starts on a new line, which can make it code.
pub fn description_start(content: &str, tag: &Tag) -> usize {
    let text = &content[tag.range.end..];
    let description = match tag.name() {
        "param" => after_name(text).trim_start(),
        "serialField" => after_reference(after_name(text)).trim_start(),
        "spec" => after_word(text).trim_start(),
        "see" if !starts_reference(text) => text.trim_start(),
        "exception" | "provides" | "see" | "throws" | "uses" => after_reference(text),
        _ => text,
    };
    let description = description.trim_start_matches(is_horizontal_whitespace_char);
    content.len() - description.strip_prefix('\n').unwrap_or(description).len()
}

/// The rest of `text` after the identifier or type parameter that starts it, which punctuation can
/// follow.
fn after_name(text: &str) -> &str {
    let text = text.trim_start();
    let len = type_parameter_len(text).unwrap_or_else(|| {
        if text.starts_with(is_identifier_start) { identifier_len(text) } else { 0 }
    });
    &text[len..]
}

/// The rest of `text` after its first word, or from the tag that comes first.
fn after_word(text: &str) -> &str {
    let text = text.trim_start();
    if text.starts_with(['@', '{']) {
        return text;
    }
    &text[text.find(char::is_whitespace).unwrap_or(text.len())..]
}

/// The rest of `text` after the reference that starts it, or from whatever else comes first.
fn after_reference(text: &str) -> &str {
    let text = text.trim_start();
    if text.starts_with('@') {
        return text;
    }
    &text[reference_len(text).unwrap_or(0)..]
}

/// Whether the `text` after `@see` starts with a reference, not with a quoted string or HTML.
fn starts_reference(text: &str) -> bool {
    text.trim_start().starts_with(|ch| ch == '#' || is_identifier_start(ch))
}

/// The length of the reference that starts `text`, whose brackets can hold white space. One that is
/// not closed before a `}` or the next block tag has none.
pub(super) fn reference_len(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut starts_line = false;
    let end = text.bytes().position(|byte| {
        match byte {
            b'(' | b'<' => depth += 1,
            b')' | b'>' => depth -= 1,
            b'}' => return true,
            b'@' if starts_line => return true,
            _ => {}
        }
        let is_whitespace = byte.is_ascii_whitespace();
        starts_line = byte == b'\n' || starts_line && is_whitespace;
        is_whitespace && depth == 0
    });
    (depth == 0).then(|| end.unwrap_or(text.len()))
}

fn parameter_name(body: &str) -> Option<&str> {
    let body = body.trim_start();
    if let Some(len) = type_parameter_len(body) {
        return Some(&body[1..len - 1]);
    }
    let end = body.find(char::is_whitespace).unwrap_or(body.len());
    (end > 0).then_some(&body[..end])
}

/// The length of `@param <T>` at the start of `text`, indentation included.
/// Its `<T>` names a type parameter, even one spelled like block HTML such as
/// `<PRE>`, and may start a later line.
pub fn type_parameter_tag_len(text: &str) -> Option<usize> {
    let tag = text.trim_start_matches(is_horizontal_whitespace_char);
    let body = tag
        .strip_prefix("@param")?
        .trim_start_matches(|ch| ch == '\n' || is_horizontal_whitespace_char(ch));
    Some(text.len() - body.len() + type_parameter_len(body)?)
}

/// The length of the `<T>` that starts `body`, where `T` is a Java identifier.
fn type_parameter_len(body: &str) -> Option<usize> {
    let rest = body.strip_prefix('<')?;
    let name_len = identifier_len(rest);
    (rest.starts_with(is_identifier_start) && rest[name_len..].starts_with('>'))
        .then_some(name_len + 2)
}

/// How many bytes at the start of `text` can be in an identifier.
fn identifier_len(text: &str) -> usize {
    text.find(|ch| identifier_part(ch).is_none()).unwrap_or(text.len())
}

pub fn tag_name_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_keeps_spaces_inside_a_member_signature() {
        assert_eq!(
            reference_len("Map#put(Object, Object) label"),
            Some("Map#put(Object, Object)".len())
        );
    }

    #[test]
    fn param_subject_strips_type_parameter_brackets() {
        assert_eq!(parameter_name("<T> the element type"), Some("T"));
        assert_eq!(parameter_name("value the value"), Some("value"));
    }
}
