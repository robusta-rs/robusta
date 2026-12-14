use robusta_allocator::Allocator;
use robusta_ast::CompilationUnit;
use robusta_diagnostics::RobustaDiagnostic;
use robusta_semantic::{
    Scoping, Semantic, SemanticBuilder, SemanticBuilderReturn, Symbol, SymbolId,
};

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

/// Where each of `diagnostic`'s labels starts, with its message.
pub fn label_starts(diagnostic: &RobustaDiagnostic) -> Vec<(u32, &str)> {
    diagnostic
        .labels
        .iter()
        .map(|label| (label.span().start, label.label().unwrap_or_default()))
        .collect()
}

/// The latest same-name variable in the nearest enclosing scope that has one,
/// which `symbol` shadows.
pub fn shadowed_variable<'a>(scoping: &Scoping<'a>, symbol: &Symbol<'a>) -> Option<SymbolId> {
    scoping.scope_ancestors(symbol.scope_id()).skip(1).find_map(|scope_id| {
        scoping
            .symbols_for_name(scope_id, symbol.ident())
            .filter(|(_, candidate)| candidate.kind().is_variable())
            .last()
            .map(|(id, _)| id)
    })
}
