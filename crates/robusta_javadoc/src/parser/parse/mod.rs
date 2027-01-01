mod html;
mod markdown;
mod tag;
mod verbatim;

use std::ops::Range;

use super::{
    JavadocKind,
    javadoc_tag::{Tag, TagForm, description_start},
    utils::columns,
};

use markdown::{Marker, OpenBlock, block_marker};
use tag::parse_block_tag;

pub use tag::tag_name_character;
pub(super) use verbatim::verbatim_ranges;
pub use verbatim::{merge_ranges, opening_fence};

/// The tags of a comment, in order, with the escapes and code around them.
#[derive(Debug, Default)]
pub struct JavadocParts {
    pub tags: Vec<Tag>,
    /// The escapes `@@`, `@*`, and `@/`.
    pub escapes: Vec<Range<usize>>,
    /// The code spans, and the lines of the code blocks, of a Markdown comment.
    pub code: Vec<Range<usize>>,
    /// The HTML comments, document types, and CDATA sections of a traditional comment.
    pub markup_declarations: Vec<Range<usize>>,
    /// The attribute values of the HTML tags of a traditional comment, with their quotes.
    pub attribute_values: Vec<Range<usize>>,
    /// The HTML tags and inline tags that keep their line breaks and get no other in a traditional
    /// comment, since a line break in one can make the `@` after it start a line.
    pub whole_tags: Vec<Range<usize>>,
    /// Whether the block tags of a traditional comment, in another order, could close a `<!--`,
    /// `<!doctype`, or HTML tag that is text, or be in a CDATA section that nothing closes.
    pub has_unclosed_html: bool,
    /// Whether the last code block has no closing fence.
    pub ends_in_fence: bool,
}

impl JavadocParts {
    /// Whether the character at `position` is in an attribute value.
    pub fn is_attribute_value(&self, position: usize) -> bool {
        self.attribute_values.iter().any(|value| value.contains(&position))
    }
}

/// Find the tags and escapes in the `content` of a comment, stepping over the code in Markdown.
///
/// As in javadoc, this comes before the Markdown is parsed, and HTML and tables are text here,
/// apart from the HTML comments, document types, and CDATA sections of a traditional comment, which
/// hold no tags, and its attribute values, which hold only inline tags.
///
/// See <https://docs.oracle.com/en/java/javase/25/docs/specs/javadoc/doc-comment-spec.html#inline-tags-and-block-tags>.
pub fn parse_javadoc(content: &str, kind: JavadocKind) -> JavadocParts {
    let mut parser = Parser {
        content,
        kind,
        position: 0,
        items: Vec::new(),
        block: OpenBlock::None,
        malformed_end: 0,
        parts: JavadocParts::default(),
    };
    parser.line(TagForm::Block);
    parser.text(TagForm::Block);
    parser.parts.ends_in_fence = matches!(parser.block, OpenBlock::Fence { .. });
    parser.parts
}

struct Parser<'a> {
    content: &'a str,
    kind: JavadocKind,
    position: usize,
    /// The columns where the text of the open list items starts.
    items: Vec<usize>,
    block: OpenBlock,
    /// Where the text of the malformed HTML tags stops being a tag.
    malformed_end: usize,
    parts: JavadocParts,
}

impl<'a> Parser<'a> {
    /// Read the text in a tag of `form` or before the first, and return whether it ends with the
    /// `}` of an inline tag.
    fn text(&mut self, form: TagForm) -> bool {
        let mut depth = 0usize;
        while let Some(&byte) = self.content.as_bytes().get(self.position) {
            match byte {
                b'\n' => {
                    self.position += 1;
                    self.line(form);
                    continue;
                }
                // An escaped line break does not start a line. A blank line after it still ends the
                // paragraph.
                b'\\' if self.is_markdown() && !self.rest()[1..].starts_with("\n\n") => {
                    let escaped = self.content[self.position + 1..].chars().next();
                    self.position += escaped.map_or(0, char::len_utf8);
                }
                b'`' if self.is_markdown() => {
                    self.code_span();
                    continue;
                }
                b'<' if !self.is_markdown() => {
                    if self.markup_declaration(form) || self.html_tag(form) {
                        continue;
                    }
                }
                b'{' if self.tag_name_len() > 0 => {
                    if !self.inline_tag() {
                        return false;
                    }
                    continue;
                }
                b'{' => depth += 1,
                b'}' if form == TagForm::Inline && depth == 0 => {
                    self.position += 1;
                    return true;
                }
                b'}' => depth = depth.saturating_sub(1),
                b'*' if self.rest()[1..].starts_with("@/") => {
                    self.position += 1;
                    self.escape();
                    continue;
                }
                _ => {}
            }
            self.position += 1;
        }
        false
    }

    /// Read the start of a line, up to its text, and every line of code before it.
    fn line(&mut self, form: TagForm) {
        while self.position < self.content.len() {
            let start = self.position;
            let line = self.line_at(start);
            let text = line.trim_start_matches(|ch| {
                matches!(ch, ' ' | '\t') || ch == '\u{c}' && !self.is_markdown()
            });
            let column = columns(&line[..line.len() - text.len()]);
            self.position += line.len() - text.len();
            if let Some(length) = self.closing_fence(text, column) {
                self.position += length;
                self.parts.code.push(start..self.position);
                return;
            }
            if !self.is_code(text, column) {
                self.line_text(text, form);
                return;
            }
            self.parts.code.push(start..start + line.len());
            self.position = (start + line.len() + 1).min(self.content.len());
        }
    }

    /// Read the escape or the block tag that starts the line of `text`.
    fn line_text(&mut self, text: &str, form: TagForm) {
        // An escape can also follow a list marker.
        let item = match block_marker(text) {
            Some(Marker::Item(width)) if self.is_markdown() => width,
            _ => 0,
        };
        if starts_with_escape(&text[item..]) {
            self.position += item;
            self.escape();
        } else if form == TagForm::Block && text.starts_with('@') {
            // The Markdown of a block tag is on its own, so nothing before it stays open.
            self.items.clear();
            self.block = OpenBlock::None;
            // Another block tag here could be read as the rest of the HTML tag.
            self.parts.has_unclosed_html |= self.position < self.malformed_end;
            let tag = parse_block_tag(&self.rest()[1..], self.position);
            let start = description_start(self.content, &tag);
            self.parts.tags.push(tag);
            self.tag_text(start);
        }
    }

    /// Read the start of a tag's text at `start`, where a block can start in the middle of a line.
    fn tag_text(&mut self, start: usize) {
        let text = self.line_at(start);
        let before = self.content[..start].trim_end_matches([' ', '\t']);
        let starts_line = before.ends_with('\n');
        if starts_line && (before.len() == start || text.starts_with('@')) {
            if before.len() < start {
                self.block = OpenBlock::Paragraph;
            }
            // The line break before the text starts its line.
            self.position = before.len() - 1;
            return;
        }
        self.position = start;
        if text.is_empty() {
            return;
        }
        if self.is_code(text, self.item_column()) {
            self.position += text.len();
            self.parts.code.push(start..self.position);
        } else if starts_line {
            self.line_text(text, TagForm::Inline);
        }
    }

    /// Step over the two characters of an escape.
    fn escape(&mut self) {
        self.parts.escapes.push(self.position..self.position + 2);
        self.position += 2;
    }

    fn is_markdown(&self) -> bool {
        self.kind == JavadocKind::Markdown
    }

    fn rest(&self) -> &'a str {
        &self.content[self.position..]
    }

    /// The line that starts at `start`, without its line ending.
    fn line_at(&self, start: usize) -> &'a str {
        let rest = &self.content[start..];
        &rest[..rest.find('\n').unwrap_or(rest.len())]
    }
}

/// Whether `text`, at the start of a line, starts with `@@` or `@*`, which stand for `@` and `*`.
///
/// See <https://docs.oracle.com/en/java/javase/25/docs/specs/javadoc/doc-comment-spec.html#escape-sequences>.
pub fn starts_with_escape(text: &str) -> bool {
    text.starts_with("@@") || text.starts_with("@*")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text of the tags and escapes in `content`, in order.
    fn tags_and_escapes(content: &str, kind: JavadocKind) -> Vec<&str> {
        let JavadocParts { tags, escapes, .. } = parse_javadoc(content, kind);
        let mut found = tags.iter().map(Tag::range).chain(escapes).collect::<Vec<_>>();
        found.sort_by_key(|range| range.start);
        found.into_iter().map(|range| &content[range]).collect()
    }

    #[test]
    fn markdown_tags_and_escapes_are_found_outside_code() {
        for (content, expected) in [
            (
                "See {@link Object `}` the\n@since label} here.",
                &["{@link Object `}` the\n@since label}"][..],
            ),
            ("See {@code `}` the\n@since 1", &["{@code `}", "@since"]),
            ("\\{@link Object the\n@since 1", &["@since"]),
            ("a\\\n@since 1", &[]),
            ("a\\\n\n    @since 1", &[]),
            ("> ```\n> int   x = {@link Object A};", &["{@link Object A}"]),
            ("a\n\n```java {@code `}\nint x;\n```\n\n*b* c", &[]),
            ("<table>\n<tr><td>\n\na\n@see Object\nbb cc\n==\n</td></tr>\n</table>", &["@see"]),
            ("<pre>\na\n@see Object\n</pre>", &["@see"]),
            ("a\n@*foo* bar", &["@*"]),
            ("a\n@@since x", &["@@"]),
            (
                "See {@link Object the\n@@since label} here.",
                &["{@link Object the\n@@since label}", "@@"],
            ),
            ("a `b {@link Object}` c", &[]),
            ("a\n\n    {@link Object}\n    @since 1", &[]),
            ("```\n@since 1\n{@link Object}\n```", &[]),
            ("See {@link Object a\n@since 1", &["{@link Object a\n@since 1"]),
            ("{@code a\n```}\n\n```\n*code*   b\n```", &["{@code a\n```}"]),
            ("See {@link Object a {@code b} c} d", &["{@link Object a {@code b} c}", "{@code b}"]),
            ("- Outer\n  -     {@link A} {@code B}", &["{@link A}", "{@code B}"]),
            ("- ```\n\n1. {@link List}", &["{@link List}"]),
            ("Text\n    ~~~\n{@link List}", &[]),
            ("1. ```\n   x\n   ```\n\n{@link List}", &["{@link List}"]),
            ("`{@code x` and {@link List}", &["{@link List}"]),
            ("Text\n\n    @param <T>\n\n{@link List}", &["{@link List}"]),
            ("{@code `} {@link List} `x`", &["{@code `}", "{@link List}"]),
            ("{@code `} `{@link Map}` {@link List}", &["{@code `}", "{@link List}"]),
            ("{@code a\n```} b\n\n{@link List}", &["{@code a\n```}", "{@link List}"]),
            ("{@code a\n~~~} b\n\n{@link List}", &["{@code a\n~~~}", "{@link List}"]),
            ("{@code <a b=\"} `{@link Map}` \">", &["{@code <a b=\"}"]),
            ("```{@code `\n} {@link List}", &["{@code `\n}", "{@link List}"]),
            ("a {@link List {@code x}", &["{@link List {@code x}"]),
            ("<pre>\n{@code </pre>}\n```\n{@link Map}", &["{@code </pre>}"]),
            ("<!--\n{@code -->}\n```\n{@link Map}", &["{@code -->}"]),
            ("<p>\n{@snippet :\n}\n```\n{@link Map}", &["{@snippet :\n}"]),
            (
                "<pre>\n{@code </pre>\n\n~~~}\n{@link List}",
                &["{@code </pre>\n\n~~~}", "{@link List}"],
            ),
            ("{@link List {a}\n@see Map", &["{@link List {a}\n@see Map"]),
            (
                "{@link List\n@see Map {@link Set the\n@since label}",
                &["{@link List\n@see Map {@link Set the\n@since label}"],
            ),
            ("<pre>\na\n\n    @Override\n</pre>\n@since 1", &["@since"]),
            ("<div>\n```\n@since 1\n```\n</div>", &[]),
            ("*@/ a", &["@/"]),
            ("- @@since x", &["@@"]),
            ("- a\n@return b\n\n    {@code x}\n@since 1", &["@return", "@since"]),
            // The description of a tag is Markdown of its own, whose first line can be code.
            ("@since\n    {@code x}", &["@since"]),
            ("@since\n   {@code x}", &["@since", "{@code x}"]),
            ("@since     {@code x}", &["@since", "{@code x}"]),
            ("@return - a\n\n      {@code x}", &["@return"]),
            ("@return - a\n\n     {@code x}", &["@return", "{@code x}"]),
            ("@return ```\n{@code x}\n@since 1\n```", &["@return"]),
            ("@return # a\n    {@code x}", &["@return"]),
            ("@return @@a @since 1", &["@return"]),
            // What a tag names is not part of its description.
            ("@throws A\n    {@code x}", &["@throws"]),
            ("@throws\n    A {@code x}", &["@throws", "{@code x}"]),
            ("@see A#b(int,\n    int)\n    {@code x}", &["@see"]),
            ("@see A#b(\n@since 1)", &["@see", "@since"]),
            ("@see A#b( {@code x}", &["@see", "{@code x}"]),
            ("@throws\n@see A", &["@throws", "@see"]),
            ("@see Map<A,\n    B>\n    {@code x}", &["@see"]),
            // `@see` can hold HTML in place of a reference.
            ("@see <em>{@code x\n@since b} c</em>", &["@see", "{@code x\n@since b}"]),
            ("@see <p>{@return </ul>\n@since b}", &["@see", "{@return </ul>\n@since b}"]),
            ("@throws <em>{@code x\n@since b} c</em>", &["@throws", "@since"]),
            ("@throws {@code x\n@since b} c", &["@throws", "@since"]),
            // All whitespace after the name of a parameter is skipped.
            ("@param a\n\n    {@code x}", &["@param", "{@code x}"]),
            ("@param a- b\n\n      {@code x}", &["@param"]),
            ("@param <T>\n    ```\n{@code x}\n```", &["@param"]),
            ("@param a\n    @@b", &["@param", "@@"]),
            ("@param a\n    @since 1", &["@param", "@since"]),
            ("@param a\n  - @@b", &["@param", "@@"]),
            ("@serialField a A # b\n    {@code x}", &["@serialField"]),
            ("@spec\n    a {@code x}", &["@spec", "{@code x}"]),
            ("@spec\n@since 1", &["@spec", "@since"]),
            ("{@return\n\n    {@code x}}", &["{@return\n\n    {@code x}}", "{@code x}"]),
            ("{@return - a\n\n      {@code x}}", &["{@return - a\n\n      {@code x}}"]),
            (
                "{@return a\n\n    {@code b} {\n}\n@since 1",
                &["{@return a\n\n    {@code b} {\n}", "@since"],
            ),
        ] {
            let found = tags_and_escapes(content, JavadocKind::Markdown);
            assert_eq!(found, expected, "{content}");
        }
    }

    #[test]
    fn traditional_tags_and_escapes_are_found_in_all_text() {
        for (content, expected) in [
            ("See {@link Object `}` the\n@since label} here.", &["{@link Object `}", "@since"][..]),
            ("See {@code `}` the\n@since 1", &["{@code `}", "@since"]),
            ("\\{@link Object the\n@since 1", &["{@link Object the\n@since 1"]),
            ("a\\\n@since 1", &["@since"]),
            ("> ```\n> int   x = {@link Object A};", &["{@link Object A}"]),
            ("a\n\n```java {@code `}\nint x;\n```\n\n*b* c", &["{@code `}"]),
            ("<table>\n<tr><td>\n\na\n@see Object\nbb cc\n==\n</td></tr>\n</table>", &["@see"]),
            ("<pre>\na\n@see Object\n</pre>", &["@see"]),
            ("a\n@*foo* bar", &["@*"]),
            ("a\n@@since x", &["@@"]),
            (
                "See {@link Object the\n@@since label} here.",
                &["{@link Object the\n@@since label}", "@@"],
            ),
            ("a `b {@link Object}` c", &["{@link Object}"]),
            ("a\n\n    {@link Object}\n    @since 1", &["{@link Object}", "@since"]),
            ("```\n@since 1\n{@link Object}\n```", &["@since", "{@link Object}"]),
            ("See {@link Object a\n@since 1", &["{@link Object a\n@since 1"]),
            ("{@code a\n```}\n\n```\n*code*   b\n```", &["{@code a\n```}"]),
            ("See {@link Object a {@code b} c} d", &["{@link Object a {@code b} c}", "{@code b}"]),
            (
                "{@link List the\n@since label}\n@see Map",
                &["{@link List the\n@since label}", "@see"],
            ),
            ("{@link List {a}\n@see Map", &["{@link List {a}\n@see Map"]),
            ("<pre>{@code {</pre>\n@param a b", &["{@code {</pre>\n@param a b"]),
            ("`a *@/ b`", &["@/"]),
            ("- @@since x", &[]),
            ("@return - a\n\n      {@code x}", &["@return", "{@code x}"]),
            ("@param\n<T> {@code x}\n@@b", &["@param", "{@code x}", "@@"]),
            // An HTML comment holds no tag, and a line break in it starts a line after it.
            ("a <!-- {@link A} --> {@link B}", &["{@link B}"]),
            ("a\n<!--\n@since 1\n--> @see A\n@see B", &["@see", "@see"]),
            ("a <!-- b --> @since 1", &[]),
            ("a <!-- b\n--> @@c", &["@@"]),
            ("a <!-- b\n@since 1", &["@since"]),
            ("a <!-->\n@since 1\n-->\n@see A", &["@see"]),
            ("{@link A <!-- } --> b} c", &["{@link A <!-- } --> b}"]),
            // So do a document type and a CDATA section, which runs to the end when nothing closes it.
            ("a <!doctype b\n@since 1\n{@link A} > c\n@see A", &["@see"]),
            ("a <!DocType\nb> @since 1", &["@since"]),
            ("a <!doctype>\n@since 1>\n@see A", &["@see"]),
            ("a <!doctype b\n@since 1", &["@since"]),
            ("a <!doctype\n@since 1", &["@since"]),
            ("a <!doctypes b\n@since 1>", &["@since"]),
            ("a <!b\n@since 1>", &["@since"]),
            ("a <![CDATA[b\n@since 1 > {@link A} ]]> c\n@see A", &["@see"]),
            ("a <![CDATA[b\n]]> @since 1", &["@since"]),
            ("a <![cdata[b\n@since 1]]>", &["@since"]),
            ("@see A\n@return <![CDATA[b\n@since 1", &["@see", "@return"]),
            ("{@link A <![CDATA[ } ]]> b} c", &["{@link A <![CDATA[ } ]]> b}"]),
            ("{@code <![CDATA[}\n@since 1\n]]>", &["{@code <![CDATA[}", "@since"]),
            ("{@code <!--}\n@since 1\n-->", &["{@code <!--}", "@since"]),
            ("a <b c=\"<!--\"> --> {@code d}\n@since 1", &["{@code d}", "@since"]),
            ("a <b c='\n@since 1\n{@code '}'>\n@see A", &["{@code '}", "@see"]),
            ("{@link A <b c=\"}\"> d} e", &["{@link A <b c=\"}\"> d}"]),
            ("{@link A<b c=\"} d\"> e}", &["{@link A<b c=\"}"]),
            ("{@link A#b(C <b c=\"} d\"> e}", &["{@link A#b(C <b c=\"}"]),
            ("{@index a<b c=\"} d\"> e}", &["{@index a<b c=\"}"]),
            ("a <b c=\"\n@since 1\n\" \"d\">", &["@since"]),
            ("a <b c:d=\"\n@since 1\n\">", &["@since"]),
            // So does a line break in an HTML tag, unless a quote, an entity or an inline tag opens
            // after it.
            ("a <b c=\"\n\"> @since 1", &["@since"]),
            ("a <p\n>@since 1", &["@since"]),
            ("a </b\n> @@c", &["@@"]),
            ("a <b\nc=d> @since 1", &["@since"]),
            ("a <b\nc=\"d\"> @since 1", &[]),
            ("a <b c=\"\nd &amp; e\"> @since 1", &[]),
            ("a <b c=\"\n{\"> @since 1", &[]),
            ("a <b c=\"\n{@code d}\"> @since 1", &["{@code d}"]),
            ("a <b c=\"{@code\nd}\"> @since 1", &["{@code\nd}"]),
            ("a <b c=\"{@code d\n}\"> @since 1", &["{@code d\n}", "@since"]),
            ("a <b c=\"{@link A\n}\"> @since 1", &["{@link A\n}"]),
            ("a <b c=\"{@systemProperty\nd}\"> @since 1", &["{@systemProperty\nd}", "@since"]),
            ("a <b\n> c @since 1", &[]),
            ("a <b,\n> @since 1", &[]),
        ] {
            let found = tags_and_escapes(content, JavadocKind::Traditional);
            assert_eq!(found, expected, "{content}");
        }
    }
}
