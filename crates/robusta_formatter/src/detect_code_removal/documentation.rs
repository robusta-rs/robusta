use robusta_allocator::Allocator;
use robusta_ast::{AstKind, Comment};
use robusta_ast_visit::Visit;
use robusta_javadoc::{Javadocs, declaration_start};
use rustc_hash::FxHashMap;

/// The declarations a documentation comment can document.
#[derive(Default)]
pub(super) struct Declarations {
    /// Each one's place among the file's, by where it starts.
    places: FxHashMap<u32, usize>,
}

impl Declarations {
    /// Collect the declarations, or none when there is no documentation comment, which spares the
    /// parse.
    pub(super) fn new(source: &str, comments: &[Comment]) -> Self {
        let mut declarations = Self::default();
        if comments.iter().any(Comment::is_documentation) {
            let allocator = Allocator::new();
            let parsed = robusta_parser::Source::from_str(source, &allocator).parse();
            declarations.visit_compilation_unit(&parsed.unit);
        }
        declarations
    }

    /// Whether `comment` is a documentation comment before a declaration, the only place Javadoc
    /// formatting rewrites one.
    pub(super) fn is_before_declaration(&self, comment: &Comment) -> bool {
        comment.is_documentation() && self.places.contains_key(&comment.attached_to)
    }

    /// The place of the declaration after each documentation comment before one, a `///` run
    /// counting once, in source order. Of several before one declaration, the last documents it.
    pub(super) fn documented(&self, source: &str, comments: &[Comment]) -> Vec<usize> {
        Javadocs::new(source, comments)
            .filter_map(|document| self.places.get(&document.attached_to()).copied())
            .collect()
    }
}

impl<'a> Visit<'a> for Declarations {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        if let Some(start) = declaration_start(kind) {
            let place = self.places.len();
            self.places.entry(start).or_insert(place);
        }
    }
}
