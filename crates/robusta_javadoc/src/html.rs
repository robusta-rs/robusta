use std::ops::Range;

use crate::structure::balanced_inline_end;

/// A block-level HTML tag that starts or ends a flow.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HtmlBlock {
    /// `<p>`
    Paragraph,
    /// `<ul>`, `<ol>`, or `<dl>`
    List,
    /// `</ul>`, `</ol>`, or `</dl>`
    ListEnd,
    /// `<li>`, `<dt>`, or `<dd>`
    ListItem,
    /// `<h1>` to `<h6>`
    Heading,
    /// `</h1>` to `</h6>`
    HeadingEnd,
    /// `<blockquote>` or `</blockquote>`
    Blockquote,
    /// `<pre>` or `<table>`, whose content keeps its line breaks and spacing.
    Preformatted,
}

impl HtmlBlock {
    /// Whether the tag starts a new flow.
    pub(crate) fn starts_flow(self) -> bool {
        self != Self::HeadingEnd
    }

    /// Whether the tag ends its flow.
    pub(crate) fn ends_flow(self) -> bool {
        matches!(self, Self::List | Self::ListEnd | Self::HeadingEnd | Self::Blockquote)
    }
}

/// Find the first block-level tag in `text` that does not start where `is_hidden`, returning its
/// kind and byte range.
pub fn find_block_tag(
    text: &str,
    is_hidden: impl Fn(usize) -> bool,
) -> Option<(HtmlBlock, usize, usize)> {
    let mut from = 0;
    while let Some(offset) = text[from..].find('<') {
        let start = from + offset;
        if let Some((block, end)) = block_tag_at(text, start)
            && !is_hidden(start)
        {
            return Some((block, start, end));
        }
        from = start + 1;
    }
    None
}

const LISTS: &[&str] = &["ul", "ol", "dl"];
const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

/// The elements other than `<p>` whose start tag closes an open `<p>`.
/// See <https://html.spec.whatwg.org/multipage/parsing.html#parsing-main-inbody>.
#[rustfmt::skip]
const BLOCK_ELEMENTS: &[&str] = &[
    "address", "article", "aside", "blockquote", "center", "dd", "details", "dialog", "dir", "div",
    "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5",
    "h6", "header", "hgroup", "hr", "li", "listing", "main", "menu", "nav", "ol", "plaintext",
    "pre", "search", "section", "summary", "table", "ul", "xmp",
];

/// Whether `text` starts with an opening or closing tag that leaves a `<p>`
/// before it empty. With `after_paragraph_tag`, a `</p>` belongs to that `<p>`.
pub fn starts_with_block_element(text: &str, after_paragraph_tag: bool) -> bool {
    let Some((closing, name, after_name)) = split_tag_name(text) else {
        return false;
    };
    let ends_paragraph = closing && !after_paragraph_tag && is_one_of(name, &["p"]);
    (ends_paragraph || is_one_of(name, BLOCK_ELEMENTS))
        && after_name
            .bytes()
            .next()
            .is_none_or(|byte| matches!(byte, b'>' | b'/') || byte.is_ascii_whitespace())
}

/// Whether `text` starts with the tag of a block-level element, next to which white space shows
/// nothing.
pub fn starts_with_block_element_tag(text: &str) -> bool {
    opens_element(text, "p") || starts_with_block_element(text, false)
}

/// Whether `text` ends with such a tag.
pub fn ends_with_block_element_tag(text: &str) -> bool {
    text.ends_with('>')
        && text.rfind('<').is_some_and(|start| starts_with_block_element_tag(&text[start..]))
}

/// Split the tag at the start of `text` into whether it is a closing tag, its
/// name, and the text after the name.
fn split_tag_name(text: &str) -> Option<(bool, &str, &str)> {
    let rest = text.strip_prefix('<')?;
    let (closing, rest) = match rest.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let name_len = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
    let (name, after_name) = rest.split_at(name_len);
    Some((closing, name, after_name))
}

fn is_one_of(name: &str, names: &[&str]) -> bool {
    names.iter().any(|candidate| name.eq_ignore_ascii_case(candidate))
}

/// The block-level HTML tag at `start`, with its end offset.
pub fn block_tag_at(text: &str, start: usize) -> Option<(HtmlBlock, usize)> {
    let (closing, name, after_name) = split_tag_name(text.get(start..)?)?;
    let named = |names: &[&str]| is_one_of(name, names);
    let block = match closing {
        false if named(&["p"]) => HtmlBlock::Paragraph,
        false if named(LISTS) => HtmlBlock::List,
        true if named(LISTS) => HtmlBlock::ListEnd,
        false if named(&["li", "dt", "dd"]) => HtmlBlock::ListItem,
        false if named(HEADINGS) => HtmlBlock::Heading,
        true if named(HEADINGS) => HtmlBlock::HeadingEnd,
        _ if named(&["blockquote"]) => HtmlBlock::Blockquote,
        _ => return None,
    };
    if after_name.starts_with('_') {
        return None;
    }
    let mut quote = None;
    let close = after_name.bytes().position(|byte| {
        if matches!(byte, b'\n' | b'\r') {
            return true;
        }
        if Some(byte) == quote {
            quote = None;
        } else if quote.is_none() && matches!(byte, b'\'' | b'"') {
            quote = Some(byte);
        }
        byte == b'>' && quote.is_none()
    })?;
    let close = if after_name.as_bytes()[close] == b'>' {
        // A quote or `>` in an inline tag of a value ends nothing.
        read_attributes(after_name, |_, _, _| true).unwrap_or(close + 1)
    } else {
        multiline_tag_end(after_name)?
    };
    let end = text.len() - after_name.len() + close;
    Some((block, end))
}

// Require complete attributes before crossing a physical line.
fn multiline_tag_end(after_name: &str) -> Option<usize> {
    read_attributes(after_name, |_, value, _| value.is_some_and(|value| !value.is_empty()))
}

/// The attribute values, with their quotes, of the start tag at the start of `text`, and the end of
/// the tag, or `None` where javadoc reads no tag with attributes.
pub fn attribute_values(text: &str) -> Option<(Vec<Range<usize>>, usize)> {
    let name = text.strip_prefix('<').filter(|name| name.starts_with(char::is_alphabetic))?;
    let attributes = name.trim_start_matches(|ch: char| ch.is_alphanumeric() || ch == '_');
    if attributes.starts_with('>') {
        return None;
    }
    let start = text.len() - attributes.len();
    let mut values = Vec::new();
    let length = read_attributes(attributes, |name, value, end| {
        let end = start + end;
        values.extend(value.map(|value| end - value.len()..end));
        !name.contains(':')
    })?;
    Some((values, start + length))
}

/// The end of the tag whose attributes `text` starts with, when `accept` takes the name, the value,
/// and the end of each.
fn read_attributes(
    text: &str,
    mut accept: impl FnMut(&str, Option<&str>, usize) -> bool,
) -> Option<usize> {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|ch: char| ch.is_ascii_whitespace());
        if let Some(after) = rest.strip_prefix('/').unwrap_or(rest).strip_prefix('>') {
            return Some(text.len() - after.len());
        }
        let (name, value, after) = split_attribute(rest)?;
        if !accept(name, value, text.len() - after.len()) {
            return None;
        }
        rest = after;
    }
}

/// Split the attribute at the start of `text` into its name, its value with any quotes, and the text
/// after it.
fn split_attribute(text: &str) -> Option<(&str, Option<&str>, &str)> {
    if !text.starts_with(char::is_alphabetic) {
        return None;
    }
    let name_end = text
        .find(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '-' | '_' | ':'))
        .unwrap_or(text.len());
    let (name, after_name) = text.split_at(name_end);
    let is_space = |ch: char| ch.is_ascii_whitespace();
    let Some(value) = after_name.trim_start_matches(is_space).strip_prefix('=') else {
        return Some((name, None, after_name));
    };
    let value = value.trim_start_matches(is_space);
    let end = match value.chars().next()? {
        quote @ ('\'' | '"') => 1 + value_end(&value[1..], |ch| ch == quote)? + 1,
        _ => {
            value_end(value, |ch| is_space(ch) || matches!(ch, '"' | '\'' | '`' | '=' | '<' | '>'))?
        }
    };
    let (value, rest) = value.split_at(end);
    Some((name, Some(value), rest))
}

/// Where the first character of `text` that `is_end` takes is, outside the inline tags.
fn value_end(text: &str, is_end: impl Fn(char) -> bool) -> Option<usize> {
    let mut position = 0;
    loop {
        let rest = &text[position..];
        let ch = rest.chars().next()?;
        if is_end(ch) {
            return Some(position);
        }
        let is_tag = rest
            .strip_prefix("{@")
            .is_some_and(|name| name.starts_with(|ch: char| ch.is_ascii_alphabetic()));
        position =
            if is_tag { balanced_inline_end(text, position)? } else { position + ch.len_utf8() };
    }
}

/// Whether `text` starts with `<!--`, which opens an HTML comment.
pub fn starts_html_comment(text: &str) -> bool {
    text.starts_with("<!--")
}

/// Whether `text` opens a `<pre>` or `<table>` element.
pub fn starts_preformatted(text: &str) -> bool {
    ["pre", "table"].into_iter().any(|name| opens_element(text, name))
}

/// The end of the `<pre>` or `<table>` element at `position`, or of `content`
/// when no closing tag at or after `from` closes the element.
pub fn preformatted_end(content: &str, position: usize, from: usize) -> Option<usize> {
    let text = &content[position..];
    let name = ["pre", "table"].into_iter().find(|name| opens_element(text, name))?;
    let open_end = position + text.find('>')? + 1;
    Some(close_end(content, open_end.max(from), name).unwrap_or(content.len()))
}

/// Whether `text` opens a `name` element.
pub fn opens_element(text: &str, name: &str) -> bool {
    text.strip_prefix('<')
        .and_then(|rest| rest.get(..name.len()))
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(name))
        && text
            .as_bytes()
            .get(name.len() + 1)
            .is_some_and(|&byte| byte == b'>' || byte.is_ascii_whitespace())
}

fn close_end(content: &str, from: usize, name: &str) -> Option<usize> {
    let close = format!("</{name}");
    let offset = content.as_bytes()[from..]
        .windows(close.len())
        .position(|window| window.eq_ignore_ascii_case(close.as_bytes()))?;
    let name_end = from + offset + close.len();
    let boundary = content.as_bytes().get(name_end).copied()?;
    if boundary != b'>' && !boundary.is_ascii_whitespace() {
        return close_end(content, name_end, name);
    }
    content[name_end..].find('>').map(|offset| name_end + offset + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_start_offsets() {
        for (text, start) in [("<p>", 1), ("<p>", 3), ("<p>", 4), ("é<p>", 1), ("", 0)] {
            assert_eq!(block_tag_at(text, start), None);
        }
        assert_eq!(block_tag_at("é<p>", 2), Some((HtmlBlock::Paragraph, 5)));
    }

    #[test]
    fn multiline_tags_require_complete_attributes() {
        for text in [
            "<p class=\"note\"\n>",
            "<p\n class=\"note\"\n>",
            "<li\n data-kind = 'note > value'\n>",
            "<h2 class\n=\nheading\n>",
            "<blockquote\n cite=example\n/>",
            "</ul\n>",
            "<p class=\"a\n\n<li> b\">",
            "<p class='{@code '\n}'>",
        ] {
            assert_eq!(block_tag_at(text, 0).map(|(_, end)| end), Some(text.len()), "{text}");
        }
        for text in [
            "<p\n prose>",
            "<p class=\"note\"\n @param value later >",
            "<p class=\"unfinished\n @param value later >",
            "<p class=note\n <li>later >",
            "<p class=\n >",
            "<p class=\"note\"\n data=x=y>",
        ] {
            assert_eq!(block_tag_at(text, 0), None, "{text}");
        }
    }

    #[test]
    fn finds_block_tags_by_name_and_ignores_others() {
        fn find(text: &str) -> Option<(HtmlBlock, &str)> {
            find_block_tag(text, |_| false).map(|(block, start, end)| (block, &text[start..end]))
        }

        assert_eq!(
            find("a <b>b</b> <P class=\"x\">c"),
            Some((HtmlBlock::Paragraph, "<P class=\"x\">"))
        );
        assert_eq!(find("one</li><LI>two"), Some((HtmlBlock::ListItem, "<LI>")));
        assert_eq!(find("x</ol>"), Some((HtmlBlock::ListEnd, "</ol>")));
        assert_eq!(find("</h3>"), Some((HtmlBlock::HeadingEnd, "</h3>")));
        assert_eq!(find("<blockquote>"), Some((HtmlBlock::Blockquote, "<blockquote>")));
        for text in ["</p>", "<pre>", "<param>", "<h7>", "a < b", "<p", "<ul_x>"] {
            assert_eq!(find(text), None, "{text}");
        }
        for text in ["<p\nprose>```", "<p\rprose>~~~", "<p class=\"note\"\nprose>```"] {
            assert_eq!(find(text), None, "{text}");
        }
    }
}
