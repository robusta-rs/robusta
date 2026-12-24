use std::cell::Cell;

use robusta_allocator::Allocator;
use robusta_ast::{AstKind, ImportKind};
use robusta_ast_visit::Visit;
use robusta_semantic::{ScopeId, SymbolId, SymbolKind};

use crate::util::{build, symbol};

#[test]
fn semantic_enhanced_for_binding_starts_at_the_body() {
    let allocator = Allocator::new();
    let source = "class A { void f() { for (String item : item) { use(item); } } }";
    let semantic = build(&allocator, source);
    let resolved = semantic
        .scoping()
        .references()
        .iter()
        .filter(|reference| reference.name() == "item" && reference.symbol_id().is_some())
        .count();
    assert_eq!(resolved, 1);
}

#[test]
fn resolve_local_types_only_from_their_declaration() {
    for (members, expected) in [
        ("void f() { L a = new L(); class L {} L b; }", &["import", "import", "type 0"][..]),
        ("void f() { class L { L next; } }", &["type 0"]),
        ("void f() { interface L { L get(); } }", &["type 0"]),
        ("void f() { enum L { X; L self() { return X; } } }", &["type 0"]),
        ("void f() { record L(L next) {} }", &["type 0"]),
        ("void f() { { class L {} } L a; }", &["import"]),
        (
            "void f() { { class L {} L a; } { L b; class L {} L c; } }",
            &["type 0", "import", "type 1"],
        ),
        (
            "void f(int n) { switch (n) { case 1: L a; class L {} L b; default: L c; } }",
            &["import", "type 0", "import"],
        ),
        (
            "void f(int n) { switch (n) { case 1: case 2: L a; class L {} L b; default: L c; } }",
            &["import", "type 0", "import"],
        ),
        ("void f() { L a; } class L {}", &["type 0"]),
        ("class L {} void f() { L a; class L {} L b; }", &["type 0", "type 1"]),
    ] {
        assert_eq!(resolve_l(&format!("class A {{ {members} }}")), expected, "{members}");
    }
}

#[test]
fn resolve_members_only_in_their_body() {
    for (declaration, expected) in [
        ("class A implements L { class L {} L a; }", &["import", "type 0"][..]),
        ("class A<T extends L> extends L { interface L {} }", &["import", "import"]),
        ("@L class A { @interface L {} }", &["import"]),
        ("interface A extends L { interface L {} L a(); }", &["import", "type 0"]),
        (
            "enum A implements L { X { L a; }; interface L {} L b; }",
            &["import", "type 0", "type 0"],
        ),
        (
            "record A(@L L a) implements L { interface L {} L b; }",
            &["type 0", "type 0", "import", "type 0"],
        ),
        ("@L @interface A { @interface L {} L a(); }", &["import", "type 0"]),
        ("class A { class L {} class B { L a; } }", &["type 0"]),
        ("class A { Object a = new Object() { class L {} L b; }; L c; }", &["type 0", "import"]),
    ] {
        assert_eq!(resolve_l(declaration), expected, "{declaration}");
    }
}

/// What each use of `L` in `declaration`, after `import p.L;`, resolves to:
/// the import, or the nth type `L` in source order.
fn resolve_l(declaration: &str) -> Vec<String> {
    let source = format!("import p.L; {declaration}");
    let allocator = Allocator::new();
    let semantic = build(&allocator, &source);
    let scoping = semantic.scoping();

    let types: Vec<SymbolId> = scoping
        .symbols_enumerated()
        .filter(|(_, symbol)| symbol.kind() == SymbolKind::Type && symbol.name() == "L")
        .map(|(symbol_id, _)| symbol_id)
        .collect();
    scoping
        .references()
        .iter()
        .filter(|reference| reference.name() == "L")
        .map(|reference| match reference.symbol_id() {
            Some(id) if matches!(scoping.symbol(id).kind(), SymbolKind::Import(_)) => {
                "import".to_string()
            }
            Some(id) => {
                let index = types.iter().position(|&ty| ty == id).unwrap();
                format!("type {index}")
            }
            None => "none".to_string(),
        })
        .collect()
}

/// The owners of the scopes a reference to `name` looks up through, innermost first.
fn scope_owners_of(source: &str, name: &str) -> Vec<&'static str> {
    let allocator = Allocator::new();
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();
    let reference = scoping
        .references()
        .iter()
        .find(|reference| reference.name() == name)
        .unwrap_or_else(|| panic!("{source}: no reference to {name}"));
    std::iter::successors(Some(reference.scope_id()), |&id| scoping.scope(id).parent_id())
        .map(|id| semantic.nodes().kind(scoping.scope(id).owner_node_id()).debug_name())
        .collect()
}

#[test]
fn scope_markers_open_each_scope_at_its_boundary() {
    let unit = "CompilationUnit";
    for (source, name, owners) in [
        // A type's own scope starts at its type parameters (JLS 6.3).
        ("@A(x) class C<T> {}", "x", vec![unit]),
        ("class C<T extends x> {}", "x", vec!["ClassDeclaration", unit]),
        ("class C<T> extends x {}", "x", vec!["ClassDeclaration", unit]),
        ("class C<T> implements x {}", "x", vec!["ClassDeclaration", unit]),
        ("class C { x y; }", "x", vec!["ClassBody", "ClassDeclaration", unit]),
        ("@A(x) interface I<T> {}", "x", vec![unit]),
        ("interface I<T> extends x {}", "x", vec!["InterfaceDeclaration", unit]),
        ("interface I { x y = 1; }", "x", vec!["InterfaceBody", "InterfaceDeclaration", unit]),
        ("@A(x) enum E {}", "x", vec![unit]),
        ("enum E implements x {}", "x", vec![unit]),
        ("enum E { A(x); }", "x", vec!["EnumBody", unit]),
        ("@A(x) @interface I {}", "x", vec![unit]),
        ("@interface I { x y(); }", "x", vec!["AnnotationInterfaceBody", unit]),
        // A record's header is in its body's scope, and its `implements` clause is not.
        ("@A(x) record R<T>() {}", "x", vec![unit]),
        ("record R<T extends x>() {}", "x", vec!["RecordDeclaration", unit]),
        ("record R(x y) {}", "x", vec!["ClassBody", "RecordDeclaration", unit]),
        ("record R() implements x {}", "x", vec!["RecordDeclaration", unit]),
        (
            "record R() { x y() {} }",
            "x",
            vec!["MethodDeclaration", "ClassBody", "RecordDeclaration", unit],
        ),
        // A method's scope is its entire declaration.
        (
            "class C { @A(x) <T> void m() {} }",
            "x",
            vec!["MethodDeclaration", "ClassBody", "ClassDeclaration", unit],
        ),
        (
            "class C { @A(x) C() {} }",
            "x",
            vec!["ConstructorDeclaration", "ClassBody", "ClassDeclaration", unit],
        ),
        ("class C { { x(); } }", "x", vec!["Block", "ClassBody", "ClassDeclaration", unit]),
        // A compact unit's implicit class holds its members, not its imports.
        ("int y = x; void m() {}", "x", vec!["CompactCompilationUnit", unit]),
        // A switch's scope starts at its block.
        (
            "void m() { switch (x) { default: y(); } }",
            "x",
            vec!["Block", "MethodDeclaration", "CompactCompilationUnit", unit],
        ),
        (
            "void m() { switch (x) { default: y(); } }",
            "y",
            vec!["SwitchStatement", "Block", "MethodDeclaration", "CompactCompilationUnit", unit],
        ),
        (
            "int z = switch (x) { default -> y; }; void m() {}",
            "x",
            vec!["CompactCompilationUnit", unit],
        ),
        (
            "int z = switch (x) { default -> y; }; void m() {}",
            "y",
            vec!["SwitchExpression", "CompactCompilationUnit", unit],
        ),
        // A resource's scope ends with the `try` block.
        (
            "void m() { try (var r = x) {} }",
            "x",
            vec!["TryStatement", "Block", "MethodDeclaration", "CompactCompilationUnit", unit],
        ),
        (
            "void m() { try { x(); } catch (E e) {} }",
            "x",
            vec![
                "Block",
                "TryStatement",
                "Block",
                "MethodDeclaration",
                "CompactCompilationUnit",
                unit,
            ],
        ),
        (
            "void m() { try {} catch (E e) { x(); } }",
            "x",
            vec![
                "Block",
                "CatchClause",
                "Block",
                "MethodDeclaration",
                "CompactCompilationUnit",
                unit,
            ],
        ),
        (
            "void m() { try {} finally { x(); } }",
            "x",
            vec!["Block", "Block", "MethodDeclaration", "CompactCompilationUnit", unit],
        ),
        (
            "void m() { for (int i = x; ; ) {} }",
            "x",
            vec!["ForStatement", "Block", "MethodDeclaration", "CompactCompilationUnit", unit],
        ),
        (
            "void m() { for (var i : x) {} }",
            "x",
            vec![
                "EnhancedForStatement",
                "Block",
                "MethodDeclaration",
                "CompactCompilationUnit",
                unit,
            ],
        ),
        (
            "Runnable f = () -> x; void m() {}",
            "x",
            vec!["LambdaExpression", "CompactCompilationUnit", unit],
        ),
    ] {
        assert_eq!(scope_owners_of(source, name), owners, "{source}: {name}");
    }
}

#[test]
fn a_compact_units_imports_stay_in_the_file_scope() {
    let allocator = Allocator::new();
    let source = "import java.util.List; void main() {}";
    let semantic = build(&allocator, source);
    let nodes = semantic.nodes();

    let scope_of = |matches: fn(AstKind<'_>) -> bool| {
        nodes.iter().find(|node| matches(node.kind())).expect("a node").scope_id()
    };
    assert_eq!(scope_of(|kind| matches!(kind, AstKind::ImportDeclaration(_))), ScopeId::ROOT);
    assert_eq!(scope_of(|kind| matches!(kind, AstKind::IdentifierName(_))), ScopeId::ROOT);
    let method = scope_of(|kind| matches!(kind, AstKind::MethodDeclaration(_)));
    assert_ne!(method, ScopeId::ROOT);
    assert!(semantic.scoping().scope(method).is_type());
}

#[test]
fn every_node_that_opens_a_scope_holds_it_after_analysis() {
    #[derive(Default)]
    struct ScopeCells(Vec<ScopeId>);

    impl Visit<'_> for ScopeCells {
        fn enter_scope(&mut self, scope_id: &Cell<Option<ScopeId>>) {
            self.0.push(scope_id.get().expect("analysis sets every scope cell"));
        }
    }

    let allocator = Allocator::new();
    let source = r"
        class C<T> {
            { }
            C() {}
            int m(int p) {
                for (;;) {}
                for (var i : p) {}
                try (var r = q) {} catch (E e) {}
                switch (p) { default: }
                Runnable f = () -> {};
                return switch (p) { default -> 1; };
            }
        }
        interface I<T> {}
        enum E {}
        record R<T>(T c) { R {} }
        @interface A {}
    ";
    let semantic = build(&allocator, source);

    let unit = semantic.nodes().compilation_unit();
    let mut cells = ScopeCells::default();
    cells.visit_compilation_unit(unit);
    assert_eq!(unit.scope_id(), ScopeId::ROOT);
    let mut opened = cells.0;
    opened.sort_unstable();
    let scopes = semantic.scoping().scopes().len();
    let expected = (0..scopes).map(ScopeId::from_usize).collect::<Vec<_>>();
    assert_eq!(opened, expected, "the walk enters each scope once");
}

#[test]
fn semantic_type_parameters_shadow_imported_types() {
    let allocator = Allocator::new();
    let source = "package p; import example.T; class A<T> { T value; }";
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();

    let (parameter, _) = symbol(scoping, SymbolKind::TypeParameter, "T");
    assert!(scoping.symbol_is_referenced(parameter));
    let (import, _) = symbol(scoping, SymbolKind::Import(ImportKind::SingleType), "T");
    assert!(!scoping.symbol_is_referenced(import));
}

#[test]
fn a_class_of_the_file_wins_over_a_static_import_of_its_name() {
    let allocator = Allocator::new();
    let semantic = build(&allocator, "import static p.C.L; class L { L next; }");
    let scoping = semantic.scoping();
    let (class, _) = symbol(scoping, SymbolKind::Type, "L");
    assert_eq!(scoping.references_for_symbol(class).count(), 1);
}
