use robusta_allocator::Allocator;
use robusta_ast::CompilationUnit;
use robusta_parser::parse;

use crate::SemanticBuilder;

/// Parse `source`, which must have no syntax errors, into `allocator`.
fn parse_unit<'a>(allocator: &'a Allocator, source: &'a str) -> &'a CompilationUnit<'a> {
    let result = parse(allocator, source);
    assert!(result.errors.is_empty(), "Failed to parse source:\n{source}\n\n{:?}", result.errors);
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
        let expected: Vec<_> = scoping
            .scopes
            .iter_enumerated()
            .filter_map(|(id, child)| (child.parent_id() == Some(scope_id)).then_some(id))
            .collect();
        assert_eq!(scoping.scope_children(scope_id), expected);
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
    for (symbol_id, symbol) in scoping.symbols_enumerated() {
        let expected: Vec<_> = scoping
            .references
            .iter_enumerated()
            .filter_map(|(id, reference)| (reference.symbol_id() == Some(symbol_id)).then_some(id))
            .collect();
        assert_eq!(scoping.resolved_reference_ids(symbol_id), expected);
        let expected: Vec<_> = scoping
            .symbols_enumerated()
            .filter_map(|(id, candidate)| {
                (candidate.declaration_node_id() == symbol.declaration_node_id()).then_some(id)
            })
            .collect();
        assert_eq!(
            scoping
                .symbols_for_declaration(symbol.declaration_node_id())
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
            expected
        );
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
    for (id, symbol) in
        scoping.symbols_enumerated().filter(|(_, symbol)| symbol.name().starts_with("first"))
    {
        let references: Vec<_> = scoping.references_for_symbol(id).collect();
        assert_eq!(references.len(), 1);
        assert_eq!(references[0].symbol_id(), Some(id));
        let declarations: Vec<_> = scoping
            .symbols_for_declaration(symbol.declaration_node_id())
            .map(|(_, symbol)| symbol.name())
            .collect();
        assert_eq!(declarations, [symbol.name()]);
    }
}

#[test]
fn javadocs_are_the_documentation_comments_that_document_a_declaration() {
    let mentioned = |source: &str| {
        let allocator = Allocator::new();
        let semantic = SemanticBuilder::new().build(parse_unit(&allocator, source)).semantic;
        ["List", "Map"]
            .map(|name| semantic.javadocs().structures().any(|structure| structure.mentions(name)))
    };

    assert_eq!(mentioned("/** First List. */\nclass A {}\n/// Second Map.\nclass B {}"), [true; 2]);
    assert_eq!(mentioned("class A { int x; /// [List]\n/// [Map]\nint y; }"), [true; 2]);
    assert_eq!(mentioned("/** List */\n/** Map */\nclass A {}"), [false, true]);
    assert_eq!(mentioned("class A { int f() { /** List */ return 0; } /// Map\n}"), [false; 2]);
    assert_eq!(mentioned("/** List */\npackage p;\nclass A {}"), [false; 2]);
    assert_eq!(mentioned("/** List */\npackage p;\n"), [true, false]);
}

#[test]
fn javadoc_structure_is_parsed_once() {
    let source = "/** First List. */\nclass A {}";
    let allocator = Allocator::new();
    let semantic = SemanticBuilder::new().build(parse_unit(&allocator, source)).semantic;

    let first = semantic.javadocs().structures().next().expect("Javadoc structure");
    let again = semantic.javadocs().structures().next().expect("Javadoc structure");
    assert!(std::ptr::eq(first, again));
}
