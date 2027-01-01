use std::ops::Range;

use crate::parser::balanced_inline_end;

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

const LISTS: &[&str] = &["ul", "ol", "dl"];
const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

/// Split the tag at the start of `text` into whether it is a closing tag, its
/// name, and the text after the name.
pub fn split_tag_name(text: &str) -> Option<(bool, &str, &str)> {
    let rest = text.strip_prefix('<')?;
    let (closing, rest) = match rest.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let (name, after_name) = split_name(rest);
    Some((closing, name, after_name))
}

/// Split the name that starts `text` from the text after it.
fn split_name(text: &str) -> (&str, &str) {
    text.split_at(text.find(|ch: char| !ch.is_alphanumeric() && ch != '_').unwrap_or(text.len()))
}

fn is_one_of(name: &str, names: &[&str]) -> bool {
    names.iter().any(|candidate| name.eq_ignore_ascii_case(candidate))
}

/// The block-level HTML tag at `start`, with its end offset.
pub fn block_tag_at(text: &str, start: usize) -> Option<(HtmlBlock, usize)> {
    let tag = text.get(start..)?;
    let (closing, name, _) = split_tag_name(tag)?;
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
    Some((block, start + read_tag(tag).ok()?.1))
}

/// Text that starts like an HTML tag and is not one.
#[derive(Debug)]
pub struct MalformedTag {
    /// Where the text stops being a tag.
    pub end: usize,
    /// Whether an attribute value that is missing or not closed starts there.
    pub is_unclosed: bool,
}

/// The attribute values, with their quotes, of the opening or closing tag at the start of `text`,
/// and the end of the tag, or an error where javadoc reads text.
pub fn read_tag(text: &str) -> Result<(Vec<Range<usize>>, usize), MalformedTag> {
    let malformed =
        |rest: &str, is_unclosed| MalformedTag { end: text.len() - rest.len(), is_unclosed };
    let (closing, _, mut rest) = split_tag_name(text)
        .filter(|(_, name, _)| name.starts_with(char::is_alphabetic))
        .ok_or_else(|| malformed(text, false))?;
    let mut values = Vec::new();
    if closing {
        let after =
            rest.trim_ascii_start().strip_prefix('>').ok_or_else(|| malformed(rest, false))?;
        return Ok((values, text.len() - after.len()));
    }
    loop {
        rest = rest.trim_ascii_start();
        if let Some(after) = rest.strip_prefix('/').unwrap_or(rest).strip_prefix('>') {
            return Ok((values, text.len() - after.len()));
        }
        if !rest.starts_with(char::is_alphabetic) {
            return Err(malformed(rest, false));
        }
        rest = rest.trim_start_matches(|ch: char| ch.is_alphanumeric() || matches!(ch, '-' | '_'));
        if let Some(value) = rest.trim_ascii_start().strip_prefix('=') {
            let value = value.trim_ascii_start();
            let len = value_len(value).ok_or_else(|| malformed(value, true))?;
            let start = text.len() - value.len();
            values.push(start..start + len);
            rest = &value[len..];
        }
    }
}

/// The length of the attribute value at the start of `text`, with any quotes, or `None` when it is
/// missing or its quote is not closed.
fn value_len(text: &str) -> Option<usize> {
    let quote = text.chars().next()?;
    if matches!(quote, '\'' | '"') {
        return Some(1 + value_end(&text[1..], |ch| ch == quote)? + 1);
    }
    let is_end =
        |ch: char| ch.is_ascii_whitespace() || matches!(ch, '"' | '\'' | '`' | '=' | '<' | '>');
    Some(value_end(text, is_end).unwrap_or(text.len()))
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

/// The length of the `<!--`, `<!doctype `, or `<![CDATA[` that starts `text`, and what closes it.
pub fn markup_declaration(text: &str) -> Option<(usize, &'static str)> {
    for (opening, closing) in [("<!--", "-->"), ("<![CDATA[", "]]>")] {
        if text.starts_with(opening) {
            return Some((opening.len(), closing));
        }
    }
    let (name, after_name) = split_name(text.strip_prefix("<!")?);
    // javadoc skips the character after the name, even a `>`.
    let skipped = after_name.chars().next()?;
    name.eq_ignore_ascii_case("doctype")
        .then(|| ("<!".len() + name.len() + skipped.len_utf8(), ">"))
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
    use cow_utils::CowUtils;

    use super::*;

    #[test]
    fn rejects_invalid_start_offsets() {
        for (text, start) in [("<p>", 1), ("<p>", 3), ("<p>", 4), ("é<p>", 1), ("", 0)] {
            assert_eq!(block_tag_at(text, start), None);
        }
        assert_eq!(block_tag_at("é<p>", 2), Some((HtmlBlock::Paragraph, 5)));
    }

    #[test]
    fn a_line_break_does_not_change_where_a_tag_ends() {
        for text in [
            "<p class=\"note\" >",
            "<p prose>",
            "<li data-kind = 'note > value' compact/>",
            "<h2 class = heading >",
            "<ul class= >",
            "<blockquote cite=example />",
            "</ul >",
            "<p class=\"a  <li> b\">",
            "<p class='{@code ' }'>",
        ] {
            for text in [text, &*text.cow_replace(' ', "\n")] {
                assert_eq!(block_tag_at(text, 0).map(|(_, end)| end), Some(text.len()), "{text}");
            }
        }
        for text in [
            "<p x y <b>",
            "<p class=\"note\" @param value later >",
            "<p class=\"unfinished @param value later >",
            "<p class=note <li>later >",
            "<p class=\"note\" data=x=y>",
            "<p xml:lang=\"en\" >",
            "<p is \"positive\" >",
            "<p / >",
            "<pé >",
            "</ul compact>",
        ] {
            for text in [text, &*text.cow_replace(' ', "\n")] {
                assert_eq!(block_tag_at(text, 0), None, "{text}");
            }
        }
    }
}
