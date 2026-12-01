use robusta_allocator::Allocator;
use robusta_ast::CompilationUnit;
use robusta_semantic::{Semantic, SemanticBuilder, SemanticBuilderReturn};

/// Parse `source`, which must have no syntax errors, into `allocator`.
pub fn parse_unit<'a>(allocator: &'a Allocator, source: &'a str) -> &'a CompilationUnit<'a> {
    let result = robusta_parser::parse(allocator, source);
    assert!(result.errors.is_empty(), "Failed to parse source:\n{source}\n\n{:?}", result.errors);
    allocator.alloc(result.unit)
}

/// Build the semantic model of `source`, which must analyze without diagnostics.
pub fn build<'a>(allocator: &'a Allocator, source: &'a str) -> Semantic<'a> {
    let result = build_with_errors(allocator, source);
    assert!(
        result.diagnostics.is_empty(),
        "Semantic analysis failed:\n{source}\n\n{:?}",
        result.diagnostics
    );
    result.semantic
}

/// Build the semantic model of `source` and keep its diagnostics.
pub fn build_with_errors<'a>(
    allocator: &'a Allocator,
    source: &'a str,
) -> SemanticBuilderReturn<'a> {
    SemanticBuilder::new().build(parse_unit(allocator, source))
}
