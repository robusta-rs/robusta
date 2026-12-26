use std::{borrow::Cow, iter, ops::Range};

use robusta_ast::Comment;
use robusta_span::Span;

use super::{
    javadoc_tag::Tag,
    parse::{JavadocParts, parse_javadoc, verbatim_ranges},
    utils,
};

/// The source form of a Java documentation comment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JavadocKind {
    /// A traditional `/** ... */` documentation comment.
    Traditional,
    /// A consecutive run of `///` end-of-line documentation comments.
    Markdown,
}

/// A documentation comment borrowed from a Java source file.
///
/// [`Javadoc::lines`] and [`Javadoc::structure`] read the delimiters and line
/// terminators as written, so a comment that spells one with a Unicode escape
/// is read through [`Javadoc::translated_structure`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Javadoc<'a> {
    text: &'a str,
    span: Span,
    kind: JavadocKind,
    /// The start of the token the comment attaches to.
    pub(crate) attached_to: u32,
}

impl<'a> Javadoc<'a> {
    /// The document at `span`, whose first or only comment is `first`.
    pub(crate) fn new(source: &'a str, span: Span, first: &Comment) -> Self {
        let kind = if first.is_block() { JavadocKind::Traditional } else { JavadocKind::Markdown };
        Self { text: span.source_text(source), span, kind, attached_to: first.attached_to }
    }

    /// The complete source slice. For Markdown Javadoc, this spans every `///`
    /// line in the run, including intervening line terminators and indentation.
    pub fn text(self) -> &'a str {
        self.text
    }

    /// The complete half-open source span of this documentation comment.
    pub fn span(self) -> Span {
        self.span
    }

    /// Whether this document uses traditional block or Markdown line syntax.
    pub fn kind(self) -> JavadocKind {
        self.kind
    }

    /// Physical content lines with the source form's conventional margin
    /// removed.
    pub fn lines(self) -> Vec<&'a str> {
        match self.kind {
            JavadocKind::Traditional => {
                let inner = &self.text[3..];
                utils::traditional_lines(inner.strip_suffix("*/").unwrap_or(inner))
            }
            JavadocKind::Markdown => utils::markdown_lines(self.text),
        }
    }

    /// Content lines with literal delimiters, after translating only the
    /// intervening line terminators and indentation. Content keeps its raw spelling.
    pub fn literal_lines(self) -> Option<Vec<&'a str>> {
        match self.kind {
            JavadocKind::Traditional => {
                (self.text.starts_with("/**") && self.text.ends_with("*/")).then(|| self.lines())
            }
            JavadocKind::Markdown => utils::markdown_literal_lines(self.text)
                .collect::<Option<Vec<_>>>()
                .map(utils::markdown_margin),
        }
    }

    /// Whether every comment delimiter is written literally in the source.
    pub fn has_literal_delimiters(self) -> bool {
        match self.kind {
            JavadocKind::Traditional => self.text.starts_with("/**") && self.text.ends_with("*/"),
            JavadocKind::Markdown => {
                utils::markdown_literal_lines(self.text).all(|line| line.is_some())
            }
        }
    }

    /// Whether no Unicode escape in this comment spells a line terminator or markup, so that
    /// [`Self::structure`] finds the lines and tags that javadoc does (JLS §3.3). A Markdown run's
    /// line terminators separate its comments.
    pub fn has_literal_markup(self) -> bool {
        match self.kind {
            JavadocKind::Traditional => !utils::has_escaped_markup(self.text, self.kind),
            JavadocKind::Markdown => {
                !self.text.contains("\\u")
                    || utils::markdown_literal_lines(self.text)
                        .flatten()
                        .all(|line| !utils::has_escaped_markup(line, self.kind))
            }
        }
    }

    /// Whether this comment is Javadoc where it stands: the token it attaches
    /// to begins one of `declaration_starts`, the sorted start offsets of the
    /// file's declarations, annotations and modifiers included.
    ///
    /// `comments` is the file's comment side-table. A comment followed by a
    /// statement, the end of a body, or another documentation comment is
    /// ordinary, since javadoc reads only the last before a declaration.
    pub fn is_attached(self, comments: &[Comment], declaration_starts: &[u32]) -> bool {
        self.documented_offset(comments)
            .is_some_and(|next| declaration_starts.binary_search(&next).is_ok())
    }

    /// Where the declaration this comment documents would start: the token it
    /// attaches to. `None` when another documentation comment comes first.
    pub fn documented_offset(self, comments: &[Comment]) -> Option<u32> {
        let first = comments.partition_point(|comment| comment.span.start < self.span.end);
        let superseded = comments[first..]
            .iter()
            .take_while(|comment| comment.attached_to == self.attached_to)
            .any(Comment::is_documentation);
        (!superseded).then_some(self.attached_to)
    }

    /// Read the block tags, inline tags, and verbatim regions.
    pub fn structure(self) -> Structure<'static> {
        let mut lines = self.lines();
        if self.kind == JavadocKind::Traditional {
            if lines.first().is_some_and(|line| line.is_empty()) {
                lines.remove(0);
            }
            if lines.last().is_some_and(|line| line.is_empty()) {
                lines.pop();
            }
        }
        Structure::new(lines.join("\n"), self.kind)
    }

    /// [`Self::structure`] of the text javadoc reads, after Unicode escape
    /// translation (JLS §3.3).
    pub fn translated_structure(self) -> Structure<'static> {
        let text = robusta_lexer::translate(self.text).cooked;
        Javadoc { text: &text, ..self }.structure()
    }
}

/// The content of a comment and the parts of it that are not prose, shared by formatting and
/// linting.
#[derive(Debug)]
pub struct Structure<'a> {
    kind: JavadocKind,
    /// The lines without their margins. In a traditional comment, a block HTML tag or an
    /// `@param <T>` on several lines is joined into one.
    content: Cow<'a, str>,
    parts: JavadocParts,
    verbatim_ranges: Vec<Range<usize>>,
}

impl<'a> Structure<'a> {
    /// Read the `content` of a comment, its lines joined after the margins are removed.
    pub fn new(content: impl Into<Cow<'a, str>>, kind: JavadocKind) -> Self {
        let mut content = content.into();
        let parts = parse_javadoc(&content, kind);
        let verbatim_ranges = match kind {
            JavadocKind::Traditional => verbatim_ranges(&mut content, &parts),
            JavadocKind::Markdown => Vec::new(),
        };
        Self { kind, content, parts, verbatim_ranges }
    }

    pub fn kind(&self) -> JavadocKind {
        self.kind
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn parts(&self) -> &JavadocParts {
        &self.parts
    }

    /// The tags that javadoc finds.
    pub fn tags(&self) -> &[Tag] {
        &self.parts.tags
    }

    /// The regions of a traditional comment that are kept as written.
    pub fn verbatim_ranges(&self) -> &[Range<usize>] {
        &self.verbatim_ranges
    }

    /// Whether the last tag is an inline tag that nothing closes, which holds everything after it.
    pub fn ends_in_unclosed_tag(&self) -> bool {
        self.tags().last().is_some_and(|tag| !tag.is_closed())
    }

    /// Whether the tags, and the number of escapes, are those of `other`, and no fence hides a tag
    /// that is put after them.
    pub fn has_tags_of(&self, other: &Self) -> bool {
        (other.parts.ends_in_fence || !self.parts.ends_in_fence)
            && self.parts.escapes.len() == other.parts.escapes.len()
            && self.tags().len() == other.tags().len()
            && iter::zip(self.tags(), other.tags())
                .all(|(tag, other)| tag.form() == other.form() && tag.name() == other.name())
    }
}

#[cfg(test)]
mod tests {
    use robusta_ast::CommentKind;

    use crate::TagForm;
    use crate::parser::tests::{comment, parse};

    use super::*;

    #[test]
    fn exposes_margin_stripped_lines_for_all_java_terminators() {
        let document = parse("/**\r\n * first\r *   second\n */");

        assert_eq!(document.lines(), ["", "first", "  second", ""]);
    }

    #[test]
    fn markup_is_literal_unless_an_escape_can_spell_it() {
        for (source, literal) in [
            ("/**\r\n * a\r * b\n */", true),
            (r"/** a \\u000a \\u0040 b \u005cu000d */", true),
            (r"/** *\u00e9* \uD83D\uDE00 \uD83D \u0000 \u005c. */", true),
            (r"/** a \u000a b */", false),
            ("/** a\r\\uu000D\n * b */", false),
            (r"/** a \uu0040since */", false),
            (r"/** <pr\u0065> */", false),
            (r"/** a\u0020b */", false),
            ("/// a\\u000a\\u0020/// b", true),
            (r"/// *a* \u00e9 _b_ \u005cu0040 \u005c c", true),
            (r"/// *a*\u00e9", false),
            (r"/// *a*\u0001", false),
            (r"/// *a*\uD83D", false),
            (r"/// _\u00a0a_", false),
            (r"/// _a\u00a0_", false),
            (r"/// \u005c*a*", false),
            ("/// a\\u005c\n/// b", false),
            ("/// a\n/// \\u0040since", false),
        ] {
            let comments = robusta_lexer::tokenize(source).comments;
            let (document, _) = Javadoc::from_comments(source, &comments).expect("Javadoc");
            assert_eq!(document.has_literal_markup(), literal, "{source:?}");
        }
    }

    #[test]
    fn a_comment_is_attached_when_a_declaration_is_the_next_token() {
        let attached = |source: &str, declaration: Option<&str>| {
            let comments = robusta_lexer::tokenize(source).comments;
            let first = comments.iter().position(Comment::is_documentation).expect("Javadoc");
            let (document, _) =
                Javadoc::from_comments(source, &comments[first..]).expect("Javadoc");
            let starts = declaration.map(|needle| {
                u32::try_from(source.find(needle).expect("declaration in source")).expect("fits")
            });
            document.is_attached(&comments, starts.as_slice())
        };

        assert!(attached("/// one\n/// two\n  @Deprecated class A {}", Some("@Deprecated")));
        assert!(attached("/// one\r\nclass A {}", Some("class")));
        assert!(attached("/// one\n\nclass A {}", Some("class")));
        assert!(attached("/// one\n// note\nclass A {}", Some("class")));
        assert!(attached(r"/// one\u000a\u0020class A {}", Some("class")));
        assert!(attached(r"/** one */\u000a/* note */\uu0009class A {}", Some("class")));
        assert!(attached("/** one */ /* note */ class A {}", Some("class")));
        assert!(attached("/** one */ // note\nclass A {}", Some("class")));
        assert!(attached("int x; /** one */ // note\nclass A {}", Some("class")));
        assert!(attached("int x; /// one\n/// two\nclass A {}", Some("class")));
        assert!(attached("int x; /* note */ /// one\nclass A {}", Some("class")));
        assert!(attached(r"int x; /** one */\u000a\u0063lass A {}", Some(r"\u0063lass")));
        assert!(attached(r"/** one */\u0020\u000a@Deprecated class A {}", Some("@Deprecated")));
        assert!(attached(r"/// one\u000a\u0040Deprecated class A {}", Some(r"\u0040Deprecated")));
        assert!(attached(r"class A { int x; /** one */\u000a\u0020int y; }", Some("int y")));
        assert!(attached("/*** banner */\nclass A {}", Some("class")));
        assert!(attached("/**/\nclass A {}", Some("class")));
        assert!(attached("/* note */ /**/ class A {}", Some("class")));
        assert!(!attached("/// note one\n/// note two\ndoThing();", None));
        assert!(!attached("/** note */ doThing();", None));
        assert!(!attached("/// trailing\n}", None));
        assert!(!attached("/// one", None));
        assert!(!attached("/** one */\n/** two */\nclass A {}", Some("class")));
        assert!(!attached("/** one */ /**/ class A {}", Some("class")));
        assert!(!attached(r"/** one */ /\u002a*/ class A {}", Some("class")));
        assert!(!attached("/// one\n\n/// two\nclass A {}", Some("class")));
        assert!(!attached("/** one */ /// two\nclass A {}", Some("class")));
        assert!(!attached("/** one */ /* note */ /** two */ class A {}", Some("class")));
        assert!(!attached("/** one */ int x; class A {}", Some("class")));
    }

    #[test]
    fn documented_offset_reads_the_token_a_comment_attaches_to() {
        let source = "int x; /** one */ // note\n/* note */ class A {}";
        let comments = robusta_lexer::tokenize(source).comments;
        let document = Javadoc::from_comment(source, &comments[0]).expect("Javadoc");

        assert_eq!(
            document.documented_offset(&comments),
            source.find("class").map(|start| u32::try_from(start).expect("fits"))
        );
    }

    #[test]
    fn exposes_block_and_inline_tag_subjects() {
        let document = parse(
            "/**\n * A {@link List#of(Object) linked list}.\n * @param value the input\n * @see Map.Entry\n * @see Map#put(Object,\n *     Object) label\n * @throws IOException on failure\n */",
        );
        let structure = document.structure();
        let tags = structure.tags();

        assert_eq!(
            tags.iter()
                .map(|tag| (tag.form(), tag.name(), tag.referenced_name()))
                .collect::<Vec<_>>(),
            [
                (TagForm::Inline, "link", Some("List#of(Object)")),
                (TagForm::Block, "param", Some("value")),
                (TagForm::Block, "see", Some("Map.Entry")),
                (TagForm::Block, "see", Some("Map#put(Object,\n    Object)")),
                (TagForm::Block, "throws", Some("IOException")),
            ]
        );
    }

    #[test]
    fn name_lookup_uses_tags_and_preserves_the_conservative_prose_fallback() {
        let structure =
            parse("/** A List in prose, not Lists. {@link Map.Entry}. @see IOException */")
                .structure();

        assert!(structure.mentions("List"));
        assert!(structure.mentions("Map"));
        assert!(structure.mentions("Entry"));
        assert!(structure.mentions("IOException"));
        assert!(!structure.mentions("Set"));
    }

    #[test]
    fn only_the_translated_structure_reads_unicode_escapes() {
        let document = parse(r"/** {@link M\u0061p} */");

        assert!(document.translated_structure().mentions("Map"));
        assert!(!document.structure().mentions("Map"));
    }

    #[test]
    fn exposes_verbatim_ranges_separately_from_reflowable_prose() {
        let document =
            parse("/**\n * Before {@code Map<{A}, B>} after.\n * <pre>call(  x);</pre>\n */");

        let structure = document.structure();
        let ranges = structure.verbatim_ranges().iter();

        assert_eq!(
            ranges.map(|range| &structure.content()[range.clone()]).collect::<Vec<_>>(),
            ["{@code Map<{A}, B>}", "<pre>call(  x);</pre>"]
        );
    }

    #[test]
    fn finds_no_tags_in_markdown_code() {
        let source = "/// Before `{@link List}`.\n/// ```java\n/// call(  value );\n/// ```";
        let document = Javadoc::from_comment(source, &comment(source, CommentKind::Line))
            .expect("test source is Markdown Javadoc");

        assert_eq!(document.structure().tags(), []);
    }
}
