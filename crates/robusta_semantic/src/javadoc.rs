use std::{borrow::Cow, cell::OnceCell};

use robusta_javadoc::{Javadoc, Structure};
use robusta_syntax::identifier::identifier_name;

/// File-local Javadoc, the documentation comments that document a
/// declaration, with lazily cached structure.
#[derive(Debug)]
pub struct JavadocFinder<'a> {
    attached: Vec<CachedJavadoc<'a>>,
}

impl<'a> JavadocFinder<'a> {
    pub fn new(attached: Vec<Javadoc<'a>>) -> Self {
        Self { attached: attached.into_iter().map(CachedJavadoc::new).collect() }
    }

    /// Whether any document [mentions](Structure::mentions) `name`.
    ///
    /// Only a document whose text can hold `name` is parsed.
    pub fn mentions(&self, name: &str) -> bool {
        let name = identifier_name(name);
        self.attached
            .iter()
            .any(|document| document.may_mention(&name) && document.structure().mentions(&name))
    }
}

#[derive(Debug)]
struct CachedJavadoc<'a> {
    document: Javadoc<'a>,
    structure: OnceCell<Structure<'static>>,
}

impl<'a> CachedJavadoc<'a> {
    fn new(document: Javadoc<'a>) -> Self {
        Self { document, structure: OnceCell::new() }
    }

    /// Whether the text holds `name`, or may spell it with an escape or an
    /// identifier-ignorable character.
    fn may_mention(&self, name: &str) -> bool {
        let text = self.document.text();
        text.contains(name) || text.contains('\\') || matches!(identifier_name(text), Cow::Owned(_))
    }

    fn structure(&self) -> &Structure<'static> {
        self.structure.get_or_init(|| self.document.translated_structure())
    }
}

#[cfg(test)]
mod tests {
    use robusta_allocator::Allocator;
    use robusta_parser::Source;

    use crate::{Semantic, SemanticBuilder};

    fn build_semantic<'a>(allocator: &'a Allocator, source: &'a str) -> Semantic<'a> {
        let result = Source::from_str(source, allocator).parse();
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        SemanticBuilder::new().build(allocator.alloc(result.unit)).semantic
    }

    #[test]
    fn javadocs_are_the_documentation_comments_that_document_a_declaration() {
        let mentioned = |source: &str| {
            let allocator = Allocator::new();
            let semantic = build_semantic(&allocator, source);
            ["List", "Map"].map(|name| semantic.javadocs().mentions(name))
        };

        assert_eq!(
            mentioned("/** First List. */\nclass A {}\n/// Second Map.\nclass B {}"),
            [true; 2]
        );
        assert_eq!(mentioned("class A { int x; /// [List]\n/// [Map]\nint y; }"), [true; 2]);
        assert_eq!(mentioned("/** List */\n/** Map */\nclass A {}"), [false, true]);
        assert_eq!(mentioned("class A { int f() { /** List */ return 0; } /// Map\n}"), [false; 2]);
        assert_eq!(mentioned("/** List */\npackage p;\nclass A {}"), [false; 2]);
        assert_eq!(mentioned("/** List */\npackage p;\n"), [true, false]);
    }

    #[test]
    fn structure_is_parsed_once() {
        let allocator = Allocator::new();
        let semantic = build_semantic(&allocator, "/** First List. */ class A {}");
        let document = &semantic.javadocs().attached[0];

        assert!(std::ptr::eq(document.structure(), document.structure()));
    }

    #[test]
    fn only_a_document_that_can_hold_the_name_is_parsed() {
        for (source, name, parsed, mentioned) in [
            ("/** {@link Map} */", "Map", true, true),
            ("/** Maps */", "Map", true, false),
            ("/** {@link List}\n * é */", "Map", false, false),
            ("/// [List]", "Map", false, false),
            (r"/** {@link M\u0061p} */", "Map", true, true),
            (r"/** {@link Gr\u00f6\u00dfe} */", "Größe", true, true),
            ("/** {@link Ma\u{200c}p} */", "Map", true, true),
            ("/** {@link Map} */", "Ma\u{200c}p", true, true),
            (r"/// [my\_type]", "my_type", true, false),
        ] {
            let source = format!("{source}\nclass A {{}}");
            let allocator = Allocator::new();
            let semantic = build_semantic(&allocator, &source);
            let finder = semantic.javadocs();

            assert_eq!(finder.mentions(name), mentioned, "{source:?}");
            assert_eq!(finder.attached[0].structure.get().is_some(), parsed, "{source:?}");
        }
    }
}
