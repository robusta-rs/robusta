use robusta_allocator::Allocator;
use robusta_ast::AstKind;
use robusta_semantic::{Reference, ReferenceKind, SymbolKind};

use crate::util::{build, symbol};

#[test]
fn methods_of_one_name_share_a_binding() {
    for source in [
        "void log(String m) {} void log(int n) {} void f() { log(1); }",
        "class A { void log(String m) {} void log(int n) {} void f() { log(1); } }",
        "interface A { void log(String m); void log(int n); default void f() { log(1); } }",
        "enum A { ; void log(String m) {} void log(int n) {} void f() { log(1); } }",
        "enum A { B { void log(String m) {} void log(int n) {} void f() { log(1); } } }",
        "record A() { void log(String m) {} void log(int n) {} void f() { log(1); } }",
        "class A { Object o = new Object() { \
         void log(String m) {} void log(int n) {} void f() { log(1); } }; }",
    ] {
        let allocator = Allocator::new();
        let semantic = build(&allocator, source);
        let scoping = semantic.scoping();

        let mut symbols = scoping.symbol_ids().filter(|&id| scoping.symbol_name(id) == "log");
        let log = symbols.next().expect("method symbol");
        assert!(symbols.next().is_none(), "{source}");
        assert_eq!(scoping.symbol_kind(log), SymbolKind::Method, "{source}");

        let methods: Vec<_> = semantic
            .nodes()
            .iter_enumerated()
            .filter_map(|(id, node)| match node.kind() {
                AstKind::MethodDeclaration(method) if method.name.name == "log" => {
                    Some((id, method))
                }
                _ => None,
            })
            .collect();
        assert_eq!(methods.len(), 2, "{source}");
        assert_eq!(scoping.symbol_declaration(log), methods[0].0, "{source}");
        assert_eq!(scoping.symbol_span(log), methods[0].1.name.span, "{source}");
        assert_eq!(
            scoping.symbol_declarations(log).collect::<Vec<_>>(),
            [methods[0].0, methods[1].0],
            "{source}"
        );
        let redeclarations = scoping.symbol_redeclarations(log);
        for (redeclaration, (id, method)) in redeclarations.iter().zip(&methods) {
            assert_eq!(redeclaration.declaration, *id, "{source}");
            assert_eq!(redeclaration.span, method.name.span, "{source}");
            assert_eq!(method.name.symbol_id(), log, "{source}");
        }

        let reference = scoping.references_for_symbol(log).next().expect("call reference");
        assert_eq!(reference.kind(), ReferenceKind::Method, "{source}");
        assert_eq!(reference.span().source_text(source), "log", "{source}");
        assert_eq!(scoping.references_for_symbol(log).count(), 1, "{source}");
    }
}

#[test]
fn a_single_declaration_has_no_redeclarations() {
    for source in ["class A { void log() {} }", "@interface A { int log(); }"] {
        let allocator = Allocator::new();
        let semantic = build(&allocator, source);
        let scoping = semantic.scoping();
        let log = symbol(scoping, SymbolKind::Method, "log");
        assert!(scoping.symbol_redeclarations(log).is_empty(), "{source}");
        assert_eq!(
            scoping.symbol_declarations(log).collect::<Vec<_>>(),
            [scoping.symbol_declaration(log)],
            "{source}"
        );
    }
}

#[test]
fn a_nested_class_binds_its_own_methods() {
    let source = "class A { void f() {} void f(int x) { f(); } \
        class B { void f(String s) {} void f(long l) { f(s()); } String s() { return null; } } }";
    let allocator = Allocator::new();
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();

    let methods: Vec<_> =
        scoping.symbol_ids().filter(|&id| scoping.symbol_name(id) == "f").collect();
    assert_eq!(methods.len(), 2);
    assert_ne!(scoping.symbol_scope_id(methods[0]), scoping.symbol_scope_id(methods[1]));
    for id in methods {
        assert_eq!(scoping.symbol_declarations(id).count(), 2);
        assert_eq!(scoping.references_for_symbol(id).count(), 1);
    }
    let calls: Vec<_> =
        scoping.references().iter().filter(|reference| reference.name() == "f").collect();
    assert_ne!(calls[0].symbol_id(), calls[1].symbol_id());
}

#[test]
fn methods_stay_apart_from_same_name_variables_and_types() {
    let source = "class A { int log; class log {} void log() {} \
        void log(int n) { log(); log = n; new log(); } }";
    let allocator = Allocator::new();
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();

    let kinds: Vec<_> = scoping
        .symbol_ids()
        .filter(|&id| scoping.symbol_name(id) == "log")
        .map(|id| scoping.symbol_kind(id))
        .collect();
    assert_eq!(kinds, [SymbolKind::Field, SymbolKind::Type, SymbolKind::Method]);
    let references: Vec<_> = scoping
        .references()
        .iter()
        .filter(|reference| reference.name() == "log")
        .map(|reference| {
            (reference.kind(), reference.symbol_id().map(|id| scoping.symbol_kind(id)))
        })
        .collect();
    assert_eq!(
        references,
        [
            (ReferenceKind::Method, Some(SymbolKind::Method)),
            (ReferenceKind::Write, Some(SymbolKind::Field)),
            (ReferenceKind::Type, Some(SymbolKind::Type)),
        ]
    );
}

#[test]
fn methods_of_a_class_take_a_call_from_a_static_import_of_their_name() {
    for (source, expected) in [
        (
            "import static p.Q.log; class A { void log() {} void log(int n) { log(); } }",
            SymbolKind::Method,
        ),
        (
            "import static p.Q.log; class A { void f() { log(); } \
             class B { void log() {} void log(int n) {} } }",
            SymbolKind::StaticImport,
        ),
    ] {
        let allocator = Allocator::new();
        let semantic = build(&allocator, source);
        let scoping = semantic.scoping();
        let call = scoping.references().iter().find(|reference| reference.name() == "log").unwrap();
        assert_eq!(call.symbol_id().map(|id| scoping.symbol_kind(id)), Some(expected), "{source}");
    }
}

#[test]
fn a_shared_method_binding_is_private_only_while_every_method_is() {
    for (source, expected) in [
        ("class A { void f() {} }", false),
        ("class A { private void f() {} }", true),
        ("class A { private void f() {} private void f(int x) {} }", true),
        ("class A { private void f() {} void f(int x) {} }", false),
        ("class A { void f() {} private void f(int x) {} }", false),
        ("class A { private void f() {} void f(int x) {} private void f(long x) {} }", false),
    ] {
        let allocator = Allocator::new();
        let semantic = build(&allocator, source);
        let scoping = semantic.scoping();
        let method = symbol(scoping, SymbolKind::Method, "f");
        assert_eq!(scoping.symbol_is_private(method), expected, "{source}");
    }
}

#[test]
fn a_member_type_binding_is_private_when_declared_private() {
    for (source, expected) in [
        ("class A { class B {} }", false),
        ("class A { private class B {} }", true),
        ("class A { private static interface B {} }", true),
        ("class A { protected enum B {} }", false),
    ] {
        let allocator = Allocator::new();
        let semantic = build(&allocator, source);
        let scoping = semantic.scoping();
        let ty = symbol(scoping, SymbolKind::Type, "B");
        assert_eq!(scoping.symbol_is_private(ty), expected, "{source}");
    }
}

#[test]
fn record_components_bind_in_the_body_scope() {
    let allocator = Allocator::new();
    let source = "record A<T>(T value) implements B<T> { T get() { return value; } }";
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();
    let nodes = semantic.nodes();

    let (body_id, body) = nodes
        .iter_enumerated()
        .find_map(|(id, node)| match node.kind() {
            AstKind::ClassBody(body) => Some((id, body)),
            _ => None,
        })
        .expect("record body");
    let component = symbol(scoping, SymbolKind::RecordComponent, "value");
    let scope_id = scoping.symbol_scope_id(component);
    assert_eq!(scoping.get_node_id(scope_id), body_id);
    assert!(scoping.scope_is_type(scope_id));
    assert_eq!(body.scope_id(), scope_id, "the header and the body share one scope");
    let read = scoping.references().iter().find(|reference| reference.name() == "value");
    assert_eq!(read.and_then(Reference::symbol_id), Some(component));

    let parameter = symbol(scoping, SymbolKind::TypeParameter, "T");
    let uses = scoping.references().iter().filter(|reference| reference.name() == "T");
    assert!(uses.map(Reference::symbol_id).eq([Some(parameter); 3]));
}

#[test]
fn compact_constructor_parameters_shadow_record_components() {
    let allocator = Allocator::new();
    let source = r"
        record A<T>(T value, String... names) {
            A {
                use(value, names);
                Runnable f = () -> use(value, names);
                Runnable g = new Runnable() { public void run() { use(value, names); } };
            }
            void method() { use(value, names); }
            static void use(Object... args) {}
        }
    ";
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();
    let nodes = semantic.nodes();

    for name in ["value", "names"] {
        let component = symbol(scoping, SymbolKind::RecordComponent, name);
        let parameter = symbol(scoping, SymbolKind::Parameter, name);
        assert_eq!(scoping.symbol_span(parameter), scoping.symbol_span(component));
        let AstKind::RecordComponent(declaration) =
            nodes.kind(scoping.symbol_declaration(component))
        else {
            panic!("the component symbol belongs to the record component");
        };
        assert_eq!(declaration.name.symbol_id.get(), Some(component));
        let AstKind::CompactConstructorDeclaration(constructor) =
            nodes.kind(scoping.symbol_declaration(parameter))
        else {
            panic!("implicit parameter belongs to the compact constructor");
        };
        assert_eq!(scoping.symbol_parts(parameter), &[constructor.body.span]);
        assert_eq!(
            scoping.get_node_id(scoping.symbol_scope_id(parameter)),
            scoping.symbol_declaration(parameter)
        );
        let uses = scoping.references().iter().filter(|reference| reference.name() == name);
        assert!(uses.map(Reference::symbol_id).eq([
            Some(parameter),
            Some(parameter),
            Some(parameter),
            Some(component),
        ]));
    }
}
