//! File-local Java semantic analysis.

mod ast_types_bitset;
mod binder;
mod builder;
mod checker;
mod completion;
mod constant_evaluation;
mod diagnostics;
mod javadoc;
mod node;
mod pattern_scope;
mod scoping;

use std::{cell::OnceCell, ops::RangeBounds};

pub use ast_types_bitset::AstTypesBitset;
pub use builder::{SemanticBuilder, SemanticBuilderReturn};
pub use completion::block_can_complete_normally;
pub use javadoc::JavadocFinder;
pub use node::{AstNode, AstNodes};
pub use robusta_syntax::{
    node::NodeId,
    reference::{Reference, ReferenceId, ReferenceKind},
    scope::ScopeId,
    symbol::{SymbolId, SymbolKind},
};
pub use scoping::{Redeclaration, Scope, Scoping, Symbol};

use robusta_ast::Comment;
use robusta_javadoc::JavadocBuilder;
use robusta_span::Span;

/// Shared file-local analysis for one compilation unit, built by [`SemanticBuilder`].
///
/// No classpath lookup, type inference, or overload resolution.
#[derive(Debug)]
pub struct Semantic<'a> {
    source_text: &'a str,
    comments: &'a [Comment],
    javadocs: OnceCell<JavadocFinder<'a>>,
    nodes: AstNodes<'a>,
    scoping: Scoping<'a>,
}

impl<'a> Semantic<'a> {
    /// The source text of the analyzed compilation unit.
    pub const fn source_text(&self) -> &'a str {
        self.source_text
    }

    /// The unit's comments in source order.
    pub const fn comments(&self) -> &'a [Comment] {
        self.comments
    }

    /// The comments that start within `range`, in source order.
    pub fn comments_range<R: RangeBounds<u32>>(&self, range: R) -> &'a [Comment] {
        robusta_ast::comments_range(self.comments, range)
    }

    /// Whether any comment starts within `span`.
    pub fn has_comments_between(&self, span: Span) -> bool {
        robusta_ast::has_comments_between(self.comments, span)
    }

    /// The unit's Javadoc, the documentation comments that document a
    /// declaration, with lazily cached structure.
    pub fn javadocs(&self) -> &JavadocFinder<'a> {
        self.javadocs.get_or_init(|| {
            let mut builder = JavadocBuilder::new(self.source_text, self.comments);
            for node in self.nodes.iter() {
                builder.retrieve_attached_javadoc(node.kind());
            }
            JavadocFinder::new(builder.build())
        })
    }

    pub const fn nodes(&self) -> &AstNodes<'a> {
        &self.nodes
    }

    pub const fn scoping(&self) -> &Scoping<'a> {
        &self.scoping
    }
}

#[cfg(test)]
mod tests {
    use robusta_allocator::Allocator;
    use robusta_ast::CompilationUnit;
    use robusta_parser::Source;

    use super::*;

    /// Parse `source`, which must have no syntax errors, into `allocator`.
    fn parse_unit<'a>(allocator: &'a Allocator, source: &'a str) -> &'a CompilationUnit<'a> {
        let result = Source::from_str(source, allocator).parse();
        assert!(
            result.diagnostics.is_empty(),
            "Failed to parse source:\n{source}\n\n{:?}",
            result.diagnostics
        );
        allocator.alloc(result.unit)
    }

    #[test]
    fn relationship_indexes_keep_declaration_and_source_order() {
        let source = "class A { int value; void use() {} void use(int value) { \
            int copy = value; { int value = copy; use(value); } use(value); } }";
        let allocator = Allocator::new();
        let built = SemanticBuilder::new().build(parse_unit(&allocator, source));
        // The block's `value` redeclares the parameter.
        assert_eq!(built.diagnostics.len(), 1);
        let scoping = built.semantic.scoping();

        for scope_id in scoping.scopes.indices() {
            for (&name, candidates) in &*scoping.cell.borrow_dependent().bindings[scope_id] {
                let expected: Vec<_> = scoping
                    .symbols_enumerated()
                    .filter_map(|(id, symbol)| {
                        (symbol.scope_id() == scope_id && symbol.ident() == name).then_some(id)
                    })
                    .collect();
                assert_eq!(&candidates[..], expected);
            }
        }
        for symbol_id in scoping.symbols.indices() {
            let expected: Vec<_> = scoping
                .references
                .iter_enumerated()
                .filter_map(|(id, reference)| {
                    (reference.symbol_id() == Some(symbol_id)).then_some(id)
                })
                .collect();
            assert_eq!(scoping.resolved_reference_ids(symbol_id), expected);
        }
        let overloads: Vec<_> =
            scoping.symbols_enumerated().filter(|(_, symbol)| symbol.name() == "use").collect();
        assert_eq!(overloads.len(), 1);
        assert_eq!(scoping.references_for_symbol(overloads[0].0).count(), 2);
        assert_eq!(scoping.symbol_declarations(overloads[0].0).count(), 2);
    }

    #[test]
    fn relationship_storage_survives_owner_moves_and_independent_drops() {
        use std::fmt::Write;

        let mut source = String::from("class A { int shared;");
        for n in 0..32 {
            write!(
                source,
                "int first{n}, second{n}; void use{n}() {{ first{n} = second{n}; shared++; }}"
            )
            .unwrap();
        }
        source.push('}');
        let allocator = Allocator::new();
        let unit = parse_unit(&allocator, &source);
        let mut results = vec![
            SemanticBuilder::new().build(unit).semantic,
            SemanticBuilder::new().build(unit).semantic,
        ];
        results.swap(0, 1);
        drop(results.pop());
        let result = results.pop().unwrap();
        drop(results);

        let scoping = result.scoping();
        let (shared, _) =
            scoping.symbols_enumerated().find(|(_, symbol)| symbol.name() == "shared").unwrap();
        assert_eq!(scoping.references_for_symbol(shared).count(), 32);
        for (id, _) in
            scoping.symbols_enumerated().filter(|(_, symbol)| symbol.name().starts_with("first"))
        {
            let references: Vec<_> = scoping.references_for_symbol(id).collect();
            assert_eq!(references.len(), 1);
            assert_eq!(references[0].symbol_id(), Some(id));
        }
    }
}
