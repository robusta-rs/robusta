use rustc_hash::FxHashMap;

use robusta_ast::{AstKind, Comment, TypeDeclaration};
use robusta_span::GetSpan;

use crate::Javadoc;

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
            .map(|document| (document.attached_to, document))
            .collect();
        Self { not_attached_docs, attached_docs: Vec::new() }
    }

    /// The documents that [`Self::retrieve_attached_javadoc`] attached, in the order of its calls.
    pub fn build(self) -> Vec<Javadoc<'a>> {
        self.attached_docs
    }

    /// Attach the document of `kind`, when it is a declaration that has one.
    #[inline]
    pub fn retrieve_attached_javadoc(&mut self, kind: AstKind<'_>) {
        // Fast path: no document is left to attach.
        if self.not_attached_docs.is_empty() {
            return;
        }
        if let Some(start) = declaration_start(kind)
            && let Some(document) = self.not_attached_docs.remove(&start)
        {
            self.attached_docs.push(document);
        }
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
    use robusta_ast::{Comment, CommentContent};
    use robusta_span::Span;

    use crate::parser::tests::line;

    use super::*;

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
