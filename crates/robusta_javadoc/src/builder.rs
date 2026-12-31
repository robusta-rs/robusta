use rustc_hash::FxHashMap;

use robusta_ast::{AstKind, Comment, TypeDeclaration};
use robusta_span::{GetSpan, Span};
use robusta_syntax::identifier::is_horizontal_whitespace_char;

use crate::Javadoc;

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
    /// comment, or Java syntax ends the run. [`JavadocBuilder`] tells whether
    /// the comment documents a declaration.
    pub fn from_comments(source: &'a str, comments: &[Comment]) -> Option<(Self, usize)> {
        let first = *comments.first()?;
        if !first.is_documentation() {
            return None;
        }
        if first.is_block() {
            return Some((Self::new(source, first.span, &first), 1));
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
        Some((Self::new(source, span, &first), consumed))
    }
}

fn markdown_lines_are_consecutive(source: &str, previous: Comment, next: Comment) -> bool {
    if previous.span.end > next.span.start {
        return false;
    }
    let gap =
        robusta_lexer::translate(&source[previous.span.end as usize..next.span.start as usize])
            .cooked;
    matches!(gap.trim_matches(is_horizontal_whitespace_char), "\n" | "\r" | "\r\n")
}

/// Source-order iterator over every traditional or grouped Markdown Javadoc
/// document in a comment side-table.
pub struct Javadocs<'a, 'comments> {
    source: &'a str,
    comments: &'comments [Comment],
    next: usize,
}

impl<'a, 'comments> Javadocs<'a, 'comments> {
    /// Iterate over all documentation comments in `comments`.
    pub fn new(source: &'a str, comments: &'comments [Comment]) -> Self {
        Self { source, comments, next: 0 }
    }
}

impl<'a> Iterator for Javadocs<'a, '_> {
    type Item = Javadoc<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        while self.next < self.comments.len() {
            let comments = &self.comments[self.next..];
            if let Some((document, consumed)) = Javadoc::from_comments(self.source, comments) {
                self.next += consumed;
                return Some(document);
            }
            self.next += 1;
        }
        None
    }
}

/// Attaches a file's documentation comments to the declarations they document.
#[derive(Default)]
pub struct JavadocBuilder<'a> {
    /// By the start of the token each attaches to.
    not_attached_docs: FxHashMap<u32, Javadoc<'a>>,
    attached_docs: Vec<Javadoc<'a>>,
}

impl<'a> JavadocBuilder<'a> {
    pub fn new(source: &'a str, comments: &[Comment]) -> Self {
        // javadoc reads only the last documentation comment before a declaration, so a later one
        // replaces those before it.
        let not_attached_docs = Javadocs::new(source, comments)
            .map(|document| (document.attached_to(), document))
            .collect();
        Self { not_attached_docs, attached_docs: Vec::new() }
    }

    /// The documents that [`Self::retrieve_attached_javadoc`] attached, in the order of its calls.
    pub fn build(self) -> Vec<Javadoc<'a>> {
        self.attached_docs
    }

    /// Attach the document of `kind`, when it is a declaration that has one, and return whether
    /// it did.
    #[inline]
    pub fn retrieve_attached_javadoc(&mut self, kind: AstKind<'_>) -> bool {
        // Fast path: no document is left to attach.
        if self.not_attached_docs.is_empty() {
            return false;
        }
        if let Some(start) = declaration_start(kind)
            && let Some(document) = self.not_attached_docs.remove(&start)
        {
            self.attached_docs.push(document);
            return true;
        }
        false
    }
}

/// Where `kind` starts, annotations and modifiers included, when it is a
/// declaration javadoc reads a documentation comment for.
pub fn declaration_start(kind: AstKind<'_>) -> Option<u32> {
    match kind {
        // javac attaches a package's Javadoc only in a unit declaring no
        // types, as package-info.java is.
        AstKind::OrdinaryCompilationUnit(unit) => match &unit.package {
            Some(package)
                if unit.types.iter().all(|ty| matches!(ty, TypeDeclaration::Empty(_))) =>
            {
                Some(package.span.start)
            }
            _ => None,
        },
        AstKind::ModuleDeclaration(_)
        | AstKind::ClassDeclaration(_)
        | AstKind::InterfaceDeclaration(_)
        | AstKind::EnumDeclaration(_)
        | AstKind::EnumConstant(_)
        | AstKind::RecordDeclaration(_)
        | AstKind::AnnotationInterfaceDeclaration(_)
        | AstKind::AnnotationInterfaceElementDeclaration(_)
        | AstKind::FieldDeclaration(_)
        | AstKind::MethodDeclaration(_)
        | AstKind::ConstructorDeclaration(_)
        | AstKind::CompactConstructorDeclaration(_) => Some(kind.span().start),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use robusta_ast::{CommentContent, CommentKind};

    use crate::{
        JavadocKind,
        parser::tests::{comment, line},
    };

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
                assert_eq!(document.translated_structure().content(), "First.\nLast.", "{gap:?}");
            }
        }
    }

    #[test]
    fn markdown_runs_stop_at_blank_lines_and_ordinary_comments() {
        let source = "/// one\n\n/// two\n// ordinary\n/// three";
        let starts = [0usize, 9, 17, 29];
        let comments = [
            line(Span::new(0, 7)),
            line(Span::new(9, 16)),
            Comment { content: CommentContent::None, ..line(Span::new(17, 28)) },
            line(Span::new(29, u32::try_from(source.len()).expect("source fits"))),
        ];
        assert_eq!(starts, comments.map(|comment| comment.span.start as usize));

        let documents = Javadocs::new(source, &comments).collect::<Vec<_>>();
        assert_eq!(documents.len(), 3);
        assert_eq!(
            documents.iter().map(|document| document.lines()).collect::<Vec<_>>(),
            [vec!["one"], vec!["two"], vec!["three"],]
        );
    }

    #[test]
    fn a_comment_is_attached_when_a_declaration_is_the_next_token() {
        // Whether the first documentation comment of `source` is the one for `declaration`.
        let attached = |source: &str, declaration: &str| {
            let comments = robusta_lexer::tokenize(source).comments;
            let document = Javadocs::new(source, &comments).next().expect("Javadoc");
            let start = source.find(declaration).expect("declaration in source");
            let builder = JavadocBuilder::new(source, &comments);
            builder.not_attached_docs.get(&u32::try_from(start).expect("fits")) == Some(&document)
        };

        assert!(attached("/// one\n/// two\n  @Deprecated class A {}", "@Deprecated"));
        assert!(attached("/// one\r\nclass A {}", "class"));
        assert!(attached("/// one\n\nclass A {}", "class"));
        assert!(attached("/// one\n// note\nclass A {}", "class"));
        assert!(attached(r"/// one\u000a\u0020class A {}", "class"));
        assert!(attached(r"/** one */\u000a/* note */\uu0009class A {}", "class"));
        assert!(attached("/** one */ /* note */ class A {}", "class"));
        assert!(attached("/** one */ // note\nclass A {}", "class"));
        assert!(attached("int x; /** one */ // note\nclass A {}", "class"));
        assert!(attached("int x; /// one\n/// two\nclass A {}", "class"));
        assert!(attached("int x; /* note */ /// one\nclass A {}", "class"));
        assert!(attached(r"int x; /** one */\u000a\u0063lass A {}", r"\u0063lass"));
        assert!(attached(r"/** one */\u0020\u000a@Deprecated class A {}", "@Deprecated"));
        assert!(attached(r"/// one\u000a\u0040Deprecated class A {}", r"\u0040Deprecated"));
        assert!(attached(r"class A { int x; /** one */\u000a\u0020int y; }", "int y"));
        assert!(attached("/*** banner */\nclass A {}", "class"));
        assert!(attached("/**/\nclass A {}", "class"));
        assert!(attached("/* note */ /**/ class A {}", "class"));
        assert!(!attached("/** one */\n/** two */\nclass A {}", "class"));
        assert!(!attached("/** one */ /**/ class A {}", "class"));
        assert!(!attached(r"/** one */ /\u002a*/ class A {}", "class"));
        assert!(!attached("/// one\n\n/// two\nclass A {}", "class"));
        assert!(!attached("/** one */ /// two\nclass A {}", "class"));
        assert!(!attached("/** one */ /* note */ /** two */ class A {}", "class"));
        assert!(!attached("/** one */ int x; class A {}", "class"));
    }

    #[test]
    fn markdown_structure_keeps_reference_names_visible() {
        let source = "/// A demo referencing [List].\n/// @see Map.Entry";
        let comments = [
            line(Span::new(0, 30)),
            line(Span::new(31, u32::try_from(source.len()).expect("source fits"))),
        ];
        let document = Javadocs::new(source, &comments).next().expect("Markdown Javadoc");
        let structure = document.structure();

        assert!(structure.mentions("List"));
        assert!(structure.mentions("Map"));
        assert!(structure.mentions("Entry"));
    }
}
