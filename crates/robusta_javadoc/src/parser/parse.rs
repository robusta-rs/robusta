use std::ops::Range;

use robusta_ast::Comment;
use robusta_span::Span;
use robusta_syntax::{
    identifier::is_horizontal_whitespace,
    line_terminator::{is_line_terminator, terminator_count},
};

use crate::{
    html::{MalformedTag, block_tag_at, read_tag, starts_html_comment, starts_preformatted},
    markdown::columns,
    structure::{balanced_inline_end, starts_with_escape},
};

use super::{
    Javadoc, JavadocKind,
    javadoc_tag::{Tag, TagForm, description_start, reference_len, tag_name_character},
    utils::run_len,
};

impl<'a> Javadoc<'a> {
    /// Recognize and borrow `comment` as Javadoc.
    pub fn from_comment(source: &'a str, comment: &Comment) -> Option<Self> {
        Self::from_comments(source, std::slice::from_ref(comment)).map(|(document, _)| document)
    }

    /// Recognize the documentation comment beginning at the front of
    /// `comments`, returning it and the number of lexer comments it consumes.
    ///
    /// Traditional Javadoc consumes one block comment. Markdown Javadoc
    /// consumes the complete consecutive `///` run; a blank line, an ordinary
    /// comment, or Java syntax ends the run. Use [`Javadoc::is_attached`] to
    /// require the comment to document a declaration.
    pub fn from_comments(source: &'a str, comments: &[Comment]) -> Option<(Self, usize)> {
        let first = *comments.first()?;
        if !first.is_documentation() {
            return None;
        }
        let attached_to = first.attached_to;
        if first.is_block() {
            let text = first.span.source_text(source);
            let kind = JavadocKind::Traditional;
            return Some((Self { text, span: first.span, kind, attached_to }, 1));
        }

        let mut consumed = 1usize;
        while let Some(next) = comments.get(consumed).copied() {
            let previous = comments[consumed - 1];
            if !next.is_line()
                || !next.is_documentation()
                || !markdown_lines_are_consecutive(source, previous, next)
            {
                break;
            }
            consumed += 1;
        }

        let last = comments[consumed - 1];
        let span = Span::new(first.span.start, last.span.end);
        let text = span.source_text(source);
        let kind = JavadocKind::Markdown;
        Some((Self { text, span, kind, attached_to }, consumed))
    }
}

fn markdown_lines_are_consecutive(source: &str, previous: Comment, next: Comment) -> bool {
    if previous.span.end > next.span.start {
        return false;
    }
    let gap =
        robusta_lexer::translate(&source[previous.span.end as usize..next.span.start as usize])
            .cooked;
    terminator_count(&gap) == 1
        && gap.bytes().all(|byte| is_horizontal_whitespace(byte) || is_line_terminator(byte))
}

/// The tags of a comment, in order, with the escapes and code around them.
#[derive(Default)]
pub struct JavadocParts {
    pub tags: Vec<Tag>,
    /// The escapes `@@`, `@*`, and `@/`.
    pub escapes: Vec<Range<usize>>,
    /// The code spans, and the lines of the code blocks, of a Markdown comment.
    pub code: Vec<Range<usize>>,
    /// The HTML comments of a traditional comment.
    pub html_comments: Vec<Range<usize>>,
    /// The attribute values of the HTML tags of a traditional comment, with their quotes.
    pub attribute_values: Vec<Range<usize>>,
    /// The HTML tags of a traditional comment that keep their line breaks and get no other, since
    /// a line break in one can make the `@` after it start a line.
    pub whole_html_tags: Vec<Range<usize>>,
    /// Whether the block tags of a traditional comment, in another order, could close a `<!--` or an
    /// HTML tag that is text.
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
/// apart from the HTML comments of a traditional comment, which hold no tags, and its attribute
/// values, which hold only inline tags.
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

/// The block that the next line can continue.
#[derive(Clone, Copy, Eq, PartialEq)]
enum OpenBlock {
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
enum Marker {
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
                b'<' if !self.is_markdown() && starts_html_comment(self.rest()) => {
                    if self.html_comment(form) {
                        continue;
                    }
                }
                b'<' if !self.is_markdown() => {
                    if self.html_tag(form) {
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

    /// End the open fence at the line of `text`, which is indented to `column`, when the line
    /// closes it or is outside its list item. A closing fence returns its length.
    fn closing_fence(&mut self, text: &str, column: usize) -> Option<usize> {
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
    fn is_code(&mut self, mut text: &str, mut column: usize) -> bool {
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
            let tag = Tag::block(&self.rest()[1..], self.position);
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

    /// Whether the line of `text` starts a block, and so ends the paragraph before it.
    fn starts_block(&self, text: &str) -> bool {
        match block_marker(text) {
            Some(Marker::Quote) => self.block != OpenBlock::Quote || text[1..].trim().is_empty(),
            marker => marker.is_some() || text.is_empty(),
        }
    }

    /// Step over a code span, or over its backticks when none after them close it.
    fn code_span(&mut self) {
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

    /// Step over an HTML comment, and return whether it is closed.
    fn html_comment(&mut self, form: TagForm) -> bool {
        let start = self.position;
        let text = &self.rest()["<!--".len()..];
        let Some(length) = text.find("-->") else {
            self.parts.has_unclosed_html |= self.block_tags_before(start).contains("-->");
            return false;
        };
        self.position += "<!---->".len() + length;
        self.parts.html_comments.push(start..self.position);
        // javadoc reads the text after a comment with a line break as the start of a line.
        if text[..length].contains('\n') {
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
    fn html_tag(&mut self, form: TagForm) -> bool {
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
                self.parts.whole_html_tags.push(tag);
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
        let inline_text = inline_tags.iter().map(|inline| {
            let Range { start, end } = inline.range();
            // White space before the `}` is text in the tags that hold inline tags, and the name
            // of a system property is not text.
            let end = match inline.name() {
                "link" | "linkplain" | "return" | "summary" => end,
                "systemProperty" => start,
                _ => self.content[..end - 1].trim_ascii_end().len(),
            };
            end - tag.start
        });
        let start = inline_text.chain(brace_or_entity).chain(quote.map(|value| value.start + 1));
        &text[start.max().unwrap_or(0)..]
    }

    /// Read an inline tag, and return whether it is closed. One that is not runs to the end.
    fn inline_tag(&mut self) -> bool {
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
        let tag =
            Tag::parse(TagForm::Inline, &self.content[name.start..body_end], start..self.position);
        self.parts.tags.insert(index, tag.with_closed(closed));
        closed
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

    /// The length of the name of the inline tag at the position, zero when there is none.
    fn tag_name_len(&self) -> usize {
        let name = self.rest().strip_prefix("{@").unwrap_or_default();
        if !name.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
            return 0;
        }
        name.find(|ch| !tag_name_character(ch)).unwrap_or(name.len())
    }

    /// The line that starts at `start`, without its line ending.
    fn line_at(&self, start: usize) -> &'a str {
        let rest = &self.content[start..];
        &rest[..rest.find('\n').unwrap_or(rest.len())]
    }

    /// The column where the text of the innermost open list item starts.
    fn item_column(&self) -> usize {
        self.items.last().copied().unwrap_or(0)
    }
}

/// The marker at the start of `text`, a line without its indentation.
fn block_marker(text: &str) -> Option<Marker> {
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

#[cfg(test)]
mod tests {
    use robusta_ast::{CommentContent, CommentKind};

    use crate::parser::tests::{comment, line};

    use super::*;

    #[test]
    fn recognizes_documentation_comments_as_the_lexer_classifies_them() {
        let document = |source, kind| Javadoc::from_comment(source, &comment(source, kind));

        assert!(document("/**\n * text\n */", CommentKind::MultiLineBlock).is_some());
        assert!(document("/*****\n * Copyright\n *****/", CommentKind::MultiLineBlock).is_some());
        assert!(document("/// text", CommentKind::Line).is_some());
        assert!(document(r"\u002f** text */", CommentKind::SingleLineBlock).is_some());
        assert!(document(r"/** text *\u002f", CommentKind::SingleLineBlock).is_some());
        assert!(document(r"\u002f// text", CommentKind::Line).is_some());
        let plain = "/* text */";
        let ordinary = Comment {
            content: CommentContent::None,
            ..comment(plain, CommentKind::SingleLineBlock)
        };
        assert!(Javadoc::from_comment(plain, &ordinary).is_none());
    }

    #[test]
    fn groups_consecutive_markdown_lines_into_one_document() {
        let source = "/// First.\r\n  ///   indented\r/// Last.";
        let comments = [
            line(Span::new(0, 10)),
            line(Span::new(14, 28)),
            line(Span::new(29, u32::try_from(source.len()).expect("source fits"))),
        ];

        let (document, consumed) =
            Javadoc::from_comments(source, &comments).expect("Markdown Javadoc run");

        assert_eq!(consumed, 3);
        assert_eq!(document.kind(), JavadocKind::Markdown);
        assert_eq!(document.lines(), ["First.", "  indented", "Last."]);
        assert_eq!(document.span(), Span::new(0, u32::try_from(source.len()).expect("fits")));
    }

    #[test]
    fn four_slash_lines_continue_the_run_as_markdown_lines() {
        let source = "/// a\n//// b\n////";
        let comments = robusta_lexer::tokenize(source).comments;

        let (document, consumed) = Javadoc::from_comments(source, &comments).expect("Javadoc");

        assert_eq!(consumed, 3);
        assert_eq!(document.lines(), [" a", "/ b", "/"]);
    }

    #[test]
    fn groups_markdown_lines_after_translating_whitespace_escapes() {
        for (gap, consumed) in [
            (r"\u000a", 2),
            (r"\u000d", 2),
            (r"\u000d\u000a", 2),
            ("\r\\u000a", 2),
            ("\\u000d\n", 2),
            (r"\uu000a\u0020\u0009\u000c", 2),
            ("\n\n", 1),
            (r"\u000a\u000a", 1),
            (r"\u000d\u000a\u000a", 1),
            ("\n\\u0020\n", 1),
            (r"\u000a\u003b", 1),
        ] {
            let source = format!("/// First.{gap}/// Last.");
            let comments = robusta_lexer::tokenize(&source).comments;
            let (document, count) = Javadoc::from_comments(&source, &comments).expect("Javadoc");

            assert_eq!(count, consumed, "{gap:?}");
            let expected_end = comments[consumed - 1].span.end;
            assert_eq!(document.span(), Span::new(0, expected_end), "{gap:?}");
            if consumed == 2 {
                let translated = robusta_lexer::translate(document.text());
                assert_eq!(
                    Javadoc { text: &translated.cooked, ..document }.lines(),
                    ["First.", "Last."],
                    "{gap:?}"
                );
            }
        }
    }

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
