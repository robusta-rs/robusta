use robusta_allocator::Allocator;
use robusta_ast::CompilationUnit;
use robusta_diagnostics::RobustaDiagnostic;
use robusta_semantic::{
    Scoping, Semantic, SemanticBuilder, SemanticBuilderReturn, Symbol, SymbolId, SymbolKind,
};

/// Parse `source`, which must have no syntax errors, into `allocator`.
pub fn parse_unit<'a>(allocator: &'a Allocator, source: &'a str) -> &'a CompilationUnit<'a> {
    let result = robusta_parser::Source::from_str(source, allocator).parse();
    assert!(
        result.diagnostics.is_empty(),
        "Failed to parse source:\n{source}\n\n{:?}",
        result.diagnostics
    );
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

/// The one symbol of `kind` called `name`.
pub fn symbol<'s, 'a>(
    scoping: &'s Scoping<'a>,
    kind: SymbolKind,
    name: &str,
) -> (SymbolId, &'s Symbol<'a>) {
    let symbols: Vec<_> = scoping
        .symbols_enumerated()
        .filter(|(_, symbol)| symbol.kind() == kind && symbol.name() == name)
        .collect();
    let [symbol] = symbols[..] else {
        panic!("expected one {kind:?} `{name}`, found {}", symbols.len());
    };
    symbol
}
