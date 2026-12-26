use std::ops::Range;

use robusta_syntax::identifier::{is_horizontal_whitespace_char, is_identifier_start};

use super::utils::{identifier_len, reference_len, starts_reference, type_parameter_len};

/// Whether a tag uses `@name` at a line boundary or `{@name ...}` inline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TagForm {
    Block,
    Inline,
}

/// A parsed Javadoc tag and the name-like subject it documents or references.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tag {
    pub(super) form: TagForm,
    pub(super) name: String,
    pub(super) referenced_name: Option<String>,
    pub(super) range: Range<usize>,
    pub(super) closed: bool,
}

impl Tag {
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
    pub fn is_literal(&self) -> bool {
        self.form == TagForm::Inline
            && (!self.closed
                || ["code", "literal", "snippet"]
                    .iter()
                    .any(|name| self.name.eq_ignore_ascii_case(name)))
    }

    /// Whether javadoc renders an inline tag as a block: a snippet, or an unclosed tag, which is
    /// an error.
    pub fn is_block(&self) -> bool {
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
