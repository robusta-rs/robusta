use robusta_allocator::Allocator;
use robusta_ast::AstKind;
use robusta_semantic::{Reference, ReferenceKind, Symbol, SymbolId, SymbolKind};
use robusta_span::Span;

use crate::util::{build, build_with_errors, label_starts, symbol};

/// The names in `example`, inside `source`, by the role they have: bindings,
/// references, and names that are never looked up.
fn names_by_role<'a>(source: &'a str, example: &str) -> [Vec<&'a str>; 3] {
    let start = u32::try_from(source.find(example).expect("the example")).unwrap();
    let span = Span::sized(start, u32::try_from(example.len()).unwrap());
    let allocator = Allocator::new();
    let semantic = build(&allocator, source);
    let mut roles = [Vec::new(), Vec::new(), Vec::new()];
    for node in semantic.nodes().iter() {
        let (role, name) = match node.kind() {
            AstKind::BindingIdentifier(name) => {
                assert!(name.symbol_id.get().is_some(), "{source}: {}", name.name);
                (0, name.span)
            }
            AstKind::IdentifierReference(name) => {
                assert!(name.reference_id.get().is_some(), "{source}: {}", name.name);
                (1, name.span)
            }
            AstKind::IdentifierName(name) => (2, name.span),
            _ => continue,
        };
        if span.contains_inclusive(name) {
            roles[role].push(name.source_text(source));
        }
    }
    roles
}

#[test]
fn names_have_the_role_their_position_gives_them() {
    let none: [&str; 0] = [];
    for (source, example, bindings, references, names) in [
        (
            "class C { void m() { System.out.println(x); } }",
            "System.out.println(x)",
            &none[..],
            &["System", "x"][..],
            &["out", "println"][..],
        ),
        (
            "class C { Object f = String::valueOf; }",
            "String::valueOf",
            &none,
            &["String"],
            &["valueOf"],
        ),
        (
            "class C { void m() { Map.Entry<K, V> e; } }",
            "Map.Entry<K, V> e",
            &["e"],
            &["Map", "K", "V"],
            &["Entry"],
        ),
        ("class C { Object f = o.new Inner(); }", "o.new Inner()", &none, &["o"], &["Inner"]),
        (
            "@SuppressWarnings(value = \"unused\") class C {}",
            "@SuppressWarnings(value = \"unused\")",
            &none,
            &["SuppressWarnings"],
            &["value"],
        ),
        (
            "class Outer { class Inner { Inner(Outer Outer.this) {} } }",
            "Inner(Outer Outer.this) {}",
            &none,
            &["Outer"],
            &["Inner", "Outer"],
        ),
        (
            "import java.util.Map.Entry;",
            "import java.util.Map.Entry;",
            &["Entry"],
            &none,
            &["java", "util", "Map", "Entry"],
        ),
        ("class C { void m() { this.<T>f(); } }", "this.<T>f()", &none, &["T"], &["f"]),
        (
            "class C { java.util.@A Map<K>.Entry<V> f; }",
            "java.util.@A Map<K>.Entry<V> f",
            &["f"],
            &["java", "A", "K", "V"],
            &["util", "Map", "Entry"],
        ),
        (
            "class C { void m() { outer: while (true) break outer; } }",
            "outer: while (true) break outer;",
            &none,
            &none,
            &none,
        ),
        ("class C { C() {} }", "C() {}", &none, &none, &["C"]),
        ("record R(int a) { R { } }", "R { }", &none, &none, &["R"]),
        (
            r"class C { int f = Sys\u0074em.\u006fut; }",
            r"Sys\u0074em.\u006fut",
            &none,
            &[r"Sys\u0074em"],
            &[r"\u006fut"],
        ),
    ] {
        let [found_bindings, found_references, found_names] = names_by_role(source, example);
        assert_eq!(found_bindings, bindings, "{source}");
        assert_eq!(found_references, references, "{source}");
        assert_eq!(found_names, names, "{source}");
    }
}

#[test]
fn a_member_name_is_not_looked_up() {
    let source = "class C { int out; void println() {} C() {} \
        void m(C c) { c.out = 1; c.println(); this.out++; Object f = c::println; g(); } }";
    let allocator = Allocator::new();
    let semantic = build(&allocator, source);
    let references = semantic
        .scoping()
        .references()
        .iter()
        .map(|reference| (reference.name(), reference.kind()))
        .collect::<Vec<_>>();
    assert_eq!(
        references,
        [
            ("C", ReferenceKind::Type),
            ("c", ReferenceKind::Read),
            ("c", ReferenceKind::Read),
            ("Object", ReferenceKind::Type),
            ("c", ReferenceKind::Read),
            ("g", ReferenceKind::Method),
        ]
    );
    let names = semantic.scoping().symbols().iter().map(Symbol::name).collect::<Vec<_>>();
    assert_eq!(names, ["C", "out", "println", "m", "c", "f"]);
}

#[test]
fn a_variable_is_written_only_as_the_operand_of_an_assignment_or_update() {
    use ReferenceKind::{Read, ReadWrite, Write};
    for (statement, kinds) in [
        ("a = b;", &[("a", Write), ("b", Read)][..]),
        ("a += b;", &[("a", ReadWrite), ("b", Read)]),
        ("a = b = c;", &[("a", Write), ("b", Write), ("c", Read)]),
        ("a = (b += c);", &[("a", Write), ("b", ReadWrite), ("c", Read)]),
        ("a++; b--;", &[("a", ReadWrite), ("b", ReadWrite)]),
        ("++a; --b;", &[("a", ReadWrite), ("b", ReadWrite)]),
        ("a = -b + ~c;", &[("a", Write), ("b", Read), ("c", Read)]),
        ("(a)++; --((b));", &[("a", ReadWrite), ("b", ReadWrite)]),
        ("(a) = b; ((a)) += c;", &[("a", Write), ("b", Read), ("a", ReadWrite), ("c", Read)]),
        (
            "(x.f) = a; (y[b]) += c;",
            &[("x", Read), ("a", Read), ("y", Read), ("b", Read), ("c", Read)],
        ),
        ("(a = b).hashCode();", &[("a", Write), ("b", Read)]),
        ("x.f = a; x.f++;", &[("x", Read), ("a", Read), ("x", Read)]),
        ("y[a] = b; y[c]++;", &[("y", Read), ("a", Read), ("b", Read), ("y", Read), ("c", Read)]),
        ("y[a = b] = c;", &[("y", Read), ("a", Write), ("b", Read), ("c", Read)]),
        ("a = a + 1;", &[("a", Write), ("a", Read)]),
        ("this.f = a; (this.f) += b;", &[("a", Read), ("b", Read)]),
    ] {
        let source = format!(
            "class C {{ int f; void m(Integer a, int b, int c, C x, int[] y) {{ {statement} }} }}"
        );
        let allocator = Allocator::new();
        let semantic = build(&allocator, &source);
        let found = semantic
            .scoping()
            .references()
            .iter()
            .filter(|reference| reference.kind() != ReferenceKind::Type)
            .filter(|reference| reference.kind() != ReferenceKind::Method)
            .map(|reference| (reference.name(), reference.kind()))
            .collect::<Vec<_>>();
        assert_eq!(found, kinds, "{statement}");
    }
}

#[test]
fn an_annotation_element_value_is_looked_up_as_a_variable() {
    let source = "import a.X; class C { static final int X = 1; @B(X) @D(X.y) int z; }";
    let allocator = Allocator::new();
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();
    let references = scoping
        .references()
        .iter()
        .map(|reference| {
            (
                reference.name(),
                reference.kind(),
                reference.symbol_id().map(|symbol| scoping.symbol(symbol).kind()),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        references,
        [
            ("B", ReferenceKind::Type, None),
            ("X", ReferenceKind::Read, Some(SymbolKind::Field)),
            ("D", ReferenceKind::Type, None),
            ("X", ReferenceKind::Read, Some(SymbolKind::Field)),
        ]
    );
}

#[test]
fn a_type_name_is_looked_up_as_a_type() {
    use ReferenceKind::{Read, Type};
    for (source, kinds) in [
        ("sealed interface I permits J, k.L {}", &[("J", Type), ("k", Type)][..]),
        (
            "module m { uses a.S; provides S with T, b.U; }",
            &[("a", Type), ("S", Type), ("T", Type), ("b", Type)],
        ),
        (
            "class C { Object f = D.this; @e.A(x) List<@B(y) String> g; }",
            &[
                ("Object", Type),
                ("D", Type),
                ("e", Type),
                ("x", Read),
                ("List", Type),
                ("B", Type),
                ("y", Read),
                ("String", Type),
            ],
        ),
    ] {
        let allocator = Allocator::new();
        let semantic = build(&allocator, source);
        let found = semantic
            .scoping()
            .references()
            .iter()
            .map(|reference| (reference.name(), reference.kind()))
            .collect::<Vec<_>>();
        assert_eq!(found, kinds, "{source}");
    }
}

#[test]
fn escaped_identifiers_share_their_cooked_symbol_identity() {
    for (declaration, reference, cooked) in [
        (r"f\u006fo", "foo", "foo"),
        ("foo", r"f\u006fo", "foo"),
        (r"\u0066oo", r"f\uuuu006fo", "foo"),
        (r"\uD835\uDC82", "𝒂", "𝒂"),
        ("𝒂", r"\uD835\uDC82", "𝒂"),
        (r"rec\u006frd", "record", "record"),
    ] {
        let source =
            format!("class A {{ int f() {{ int {declaration} = 1; return {reference}; }} }}");
        let allocator = Allocator::new();
        let semantic = build(&allocator, &source);
        let scoping = semantic.scoping();
        let (symbol_id, local) = symbol(scoping, SymbolKind::LocalVariable, cooked);
        assert_eq!(local.name_span().source_text(&source), declaration);
        let references = scoping.references_for_symbol(symbol_id).collect::<Vec<_>>();
        assert_eq!(references.len(), 1, "{source}");
        assert_eq!(references[0].name(), cooked);
        assert_eq!(references[0].span().source_text(&source), reference);
        let identifiers = semantic
            .nodes()
            .iter()
            .filter_map(|node| match node.kind() {
                AstKind::BindingIdentifier(binding)
                    if binding.span.source_text(&source) == declaration =>
                {
                    Some(binding.name)
                }
                AstKind::IdentifierReference(name)
                    if name.span.source_text(&source) == reference =>
                {
                    Some(name.name)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(identifiers, [cooked, cooked]);
    }
}

#[test]
fn identifier_ignorable_spellings_share_names_and_preserve_spans() {
    for ch in [
        '\u{0000}', '\u{0008}', '\u{000e}', '\u{001b}', '\u{007f}', '\u{0085}', '\u{009f}',
        '\u{00ad}', '\u{200c}', '\u{2060}', '\u{feff}',
    ] {
        let escaped = ch
            .encode_utf16(&mut [0; 2])
            .iter()
            .map(|unit| format!("\\u{unit:04x}"))
            .collect::<Vec<_>>()
            .concat();
        for spelling in [format!("coun{ch}t"), format!("coun{escaped}t")] {
            for (declaration, reference) in [(&spelling[..], "count"), ("count", &spelling[..])] {
                for (use_site, kind, is_mutated) in [
                    (format!("return {reference};"), ReferenceKind::Read, false),
                    (format!("{reference} = 1; return 0;"), ReferenceKind::Write, true),
                    (format!("{reference}++; return 0;"), ReferenceKind::ReadWrite, true),
                ] {
                    let source =
                        format!("class A {{ int f() {{ int {declaration} = 1; {use_site} }} }}");
                    let allocator = Allocator::new();
                    let semantic = build(&allocator, &source);
                    let scoping = semantic.scoping();
                    let (id, local) = symbol(scoping, SymbolKind::LocalVariable, "count");
                    assert_eq!(local.name_span().source_text(&source), declaration);
                    let references: Vec<_> = scoping.references_for_symbol(id).collect();
                    assert_eq!(references.len(), 1, "{source:?}");
                    assert_eq!(references[0].name(), "count");
                    assert_eq!(references[0].span().source_text(&source), reference);
                    assert_eq!(references[0].kind(), kind);
                    assert_eq!(scoping.symbol_is_mutated(id), is_mutated);
                }
            }
        }
    }
}

#[test]
fn names_that_only_look_alike_are_different_names() {
    for (declaration, reference) in
        [("Á", "A\u{0301}"), ("a", "α"), ("count", "coun\u{034f}t"), ("count", "coun\u{fe0f}t")]
    {
        let source =
            format!("class A {{ int f() {{ int {declaration} = 1; return {reference}; }} }}");
        let allocator = Allocator::new();
        let semantic = build(&allocator, &source);
        let scoping = semantic.scoping();
        let (local, _) = symbol(scoping, SymbolKind::LocalVariable, declaration);
        assert!(!scoping.symbol_is_referenced(local));
        assert!(
            scoping
                .references()
                .iter()
                .find(|r| r.name() == reference)
                .unwrap()
                .symbol_id()
                .is_none()
        );
    }
}

#[test]
fn supplementary_ignorable_characters_make_another_name() {
    for (spelling, name) in [
        ("coun\u{1d173}t", "coun\u{1d173}t"),
        (r"coun\uD834\uDD73t", "coun\u{1d173}t"),
        ("coun\u{e0001}t", "coun\u{e0001}t"),
        (r"coun\uDB40\uDC01t", "coun\u{e0001}t"),
    ] {
        let source = format!(
            "class A {{ int count; int {spelling}; \
             int f() {{ int {spelling} = 1; int count = 2; return {spelling} - count; }} }}"
        );
        let allocator = Allocator::new();
        let semantic = build(&allocator, &source);
        let scoping = semantic.scoping();
        for (written, name) in [(spelling, name), ("count", "count")] {
            symbol(scoping, SymbolKind::Field, name);
            let (id, local) = symbol(scoping, SymbolKind::LocalVariable, name);
            assert_eq!(local.name_span().source_text(&source), written);
            let references: Vec<_> = scoping.references_for_symbol(id).collect();
            assert_eq!(references.len(), 1, "{source:?}");
            assert_eq!(references[0].span().source_text(&source), written);
        }
    }
}

#[test]
fn escaped_imports_and_type_references_share_the_cooked_qualified_name() {
    for source in [
        r"import java.ut\u0069l.L\u0069st; class A { List field; }",
        r"import java.util.List; class A { L\u0069st field; }",
    ] {
        let allocator = Allocator::new();
        let semantic = build(&allocator, source);
        let unit = semantic.nodes().compilation_unit();
        assert_eq!(unit.imports().next().unwrap().name.dotted(), "java.util.List");
        let scoping = semantic.scoping();
        let (import, _) = symbol(scoping, SymbolKind::TypeImport, "List");
        assert!(scoping.symbol_is_referenced(import));
    }
}

#[test]
fn receiver_parameters_declare_no_symbol() {
    let allocator = Allocator::new();
    let source = "class A { void f(A this, int value) {} class B { B(A A.this) {} } }";
    let semantic = build(&allocator, source);
    let parameters = semantic
        .scoping()
        .symbols_enumerated()
        .filter(|(_, symbol)| symbol.kind() == SymbolKind::Parameter)
        .map(|(_, symbol)| symbol.name())
        .collect::<Vec<_>>();
    assert_eq!(parameters, ["value"]);
}

#[test]
fn an_underscore_declares_no_symbol() {
    let allocator = Allocator::new();
    let source = "class _ { int _; int _(int _) { int _ = 1; _ = 2; return _; } }";
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();

    assert_eq!(scoping.symbols_enumerated().count(), 0);
    let references = scoping
        .references()
        .iter()
        .map(|reference| (reference.name(), reference.kind(), reference.symbol_id()))
        .collect::<Vec<_>>();
    assert_eq!(references, [("_", ReferenceKind::Write, None), ("_", ReferenceKind::Read, None)]);
}

#[test]
fn qualified_super_qualifiers_name_types() {
    let allocator = Allocator::new();
    let source = "interface I { default void m() {} } class A implements I { \
        void f() { int I = 0; Runnable r = I.super::m; I.super.m(); } }";
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();

    let kinds = scoping
        .references()
        .iter()
        .filter(|reference| reference.name() == "I")
        .map(Reference::kind)
        .collect::<Vec<_>>();
    // `implements I`, `I.super::m`, and `I.super.m()`.
    assert_eq!(kinds, [ReferenceKind::Type; 3]);
    let (local, _) = symbol(scoping, SymbolKind::LocalVariable, "I");
    assert!(!scoping.symbol_is_referenced(local));
}

#[test]
fn resolve_breaks_priority_ties_toward_the_earliest_declaration() {
    // Both imports have the same priority, so the first one wins.
    let allocator = Allocator::new();
    let source = "import static p.A.f; import static p.B.f; class C { void g() { f(); } }";
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();

    let imports: Vec<SymbolId> = scoping
        .symbols_enumerated()
        .filter(|(_, symbol)| symbol.name() == "f")
        .map(|(symbol_id, _)| symbol_id)
        .collect();
    assert_eq!(imports.len(), 2);
    let earliest = imports[0];

    let call = scoping
        .references()
        .iter()
        .find(|reference| reference.name() == "f")
        .expect("call reference");
    assert_eq!(call.symbol_id(), Some(earliest));
}

/// The names the class with `members` redeclares, in source order.
fn redeclared_names(members: &str) -> Vec<String> {
    redeclared_names_in(&format!("class A {{ {members} }}"))
}

/// The names `source` redeclares, in source order.
fn redeclared_names_in(source: &str) -> Vec<String> {
    let allocator = Allocator::new();
    build_with_errors(&allocator, source)
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.labels[1].span().source_text(source).to_owned())
        .collect()
}

#[test]
fn a_local_or_parameter_redeclared_in_its_scope_is_an_error() {
    for (members, expected) in [
        ("void m() { int x = 1; int x = 2; }", &["x"][..]),
        ("void m() { int x = 1, x = 2; }", &["x"]),
        ("void m(int p) { int p = 0; }", &["p"]),
        ("void m(int p) { { int p = 0; } }", &["p"]),
        ("void m(int a, int a) {}", &["a"]),
        ("void m() { try {} catch (RuntimeException e) { int e = 0; } }", &["e"]),
        ("void m(int p) { Runnable r = () -> { int p = 0; }; }", &["p"]),
        ("void m(int p) { IntUnaryOperator f = p -> p; }", &["p"]),
        ("void m() { IntBinaryOperator f = (a, a) -> a; }", &["a"]),
        ("void m() { IntUnaryOperator x = x -> 1; }", &["x"]),
        ("void m(Object o) { if (o instanceof String s) { String s = \"\"; } }", &["s"]),
        ("void m(Object o) { if (!(o instanceof String s)) return; String s = \"\"; }", &["s"]),
        (
            "void m(Object o, int n) { if (!(o instanceof String s)) \
             switch (n) { case 1 -> throw new Error(); default -> throw new Error(); } \
             String s = \"\"; }",
            &["s"],
        ),
        (
            "void m(Object o, Object t) { if (o instanceof String s && t instanceof String s) {} }",
            &["s"],
        ),
        ("void m() { for (int i = 0; i < 1; i++) { int i = 0; } }", &["i"]),
        ("void m(List<String> l) { for (String s : l) { String s = \"\"; } }", &["s"]),
        ("void m() throws Exception { try (AutoCloseable r = null) { int r = 0; } }", &["r"]),
        ("void m(int k) { switch (k) { case 1: int x = 1; break; case 2: int x = 2; } }", &["x"]),
        ("record R(int x) { R { int x = 0; } }", &["x"]),
        ("void m(int x) { int x = 0; int x = 1; }", &["x", "x"]),
        // A class declared in the scope may reuse the name (JLS 6.4).
        ("void m() { int x = 0; class L { void f() { int x = 1; } } }", &[]),
        ("void m(int x) { new Object() { int x; void f(int x) { int y = x; } }; }", &[]),
        ("void m(int x) { new Object() { IntUnaryOperator f = x -> x; }; }", &[]),
        ("record R(int x) { void f() { int x = 0; } }", &[]),
        ("int x; void m() { int x = 0; }", &[]),
        ("void m(int x) {} void n(int x) {}", &[]),
        ("void m() { { int x = 0; } { int x = 0; } }", &[]),
        ("void m() { for (int i = 0; i < 1; i++) {} for (int i = 0; i < 1; i++) {} }", &[]),
        ("void m(List<String> l) { for (String s : l) {} String s = \"\"; }", &[]),
        ("void m(List<String> l) { for (String s : l.stream().map(s -> s).toList()) {} }", &[]),
        ("void m() throws Exception { try (AutoCloseable r = null) {} int r = 0; }", &[]),
        (
            "void m() { try {} catch (IllegalStateException e) {} catch (RuntimeException e) {} }",
            &[],
        ),
        ("void m() { try {} catch (RuntimeException e) {} int e = 0; }", &[]),
        ("void m() { Runnable a = () -> { int y = 0; }; Runnable b = () -> { int y = 0; }; }", &[]),
        ("void m() { Runnable r = () -> { int y = 0; }; int y = 0; }", &[]),
        ("void m() { { int x = 0; } IntUnaryOperator f = x -> x; }", &[]),
        ("void m() { int _ = 1; int _ = 2; }", &[]),
        (
            "void m(int k) { switch (k) { case 1 -> { int x = 0; } default -> { int x = 0; } } }",
            &[],
        ),
        ("void m(Object o) { if (o instanceof String s) {} if (o instanceof Integer s) {} }", &[]),
        ("void m(Object o) { if (o instanceof String s) {} else { String s = \"\"; } }", &[]),
        (
            "void m(Object o) { if (!(o instanceof String s)) { o.hashCode(); } String s = \"\"; }",
            &[],
        ),
        ("void m(Object o) { while (!(o instanceof String s)) { break; } String s = \"\"; }", &[]),
        (
            "void m(Object o) { while (!(o instanceof String s)) { for (;;) break; } String s = \"\"; }",
            &["s"],
        ),
        // No `break` has the loop that introduces `s` as its target. javac 17
        // accepts these.
        (
            "void m(Object o, boolean c) { l: { while (!(o instanceof String s)) { \
             if (c) break l; } String s = \"\"; } }",
            &["s"],
        ),
        (
            "void m(Object o, int n) { while (!(o instanceof String s)) { \
             switch (n) { case 1: break; } } String s = \"\"; }",
            &["s"],
        ),
        (
            "void m(Object o, int n) { while (!(o instanceof String s)) { \
             switch (n) { case 1 -> n++; default -> n--; } } String s = \"\"; }",
            &["s"],
        ),
        // javac alone rejects this one: it keeps the pattern variable in scope.
        (
            "void m(Object o, int n) { do if (!(o instanceof String s)) return; \
             while (n++ < 3); String s = \"\"; }",
            &[],
        ),
        // javac 17 rejects this one, for the same reason.
        (
            "void m(Object o, boolean c) { l: if (!(o instanceof String s)) { \
             if (c) break l; return; } String s = \"\"; }",
            &[],
        ),
        // Whether these `switch` and `while` statements can complete normally
        // depends on declarations outside the file.
        (
            "void m(Object o, int n) { if (!(o instanceof String s)) \
             switch (n) { case Integer.MAX_VALUE -> throw new Error(); } String s = \"\"; }",
            &[],
        ),
        (
            "boolean on; void m(Object o) { if (!(o instanceof String s)) while (A.on) {} \
             String s = \"\"; }",
            &[],
        ),
        (
            "void m(Object o) { switch (o) { case String s -> {} case Integer s -> {} default -> {} } }",
            &[],
        ),
        (
            "void m(Object o) { switch (o) { case String s: break; case Integer s: break; default: } }",
            &[],
        ),
    ] {
        assert_eq!(redeclared_names(members), expected, "{members}");
    }
}

#[test]
fn a_class_member_or_import_redeclared_in_its_scope_is_an_error() {
    for (source, expected) in [
        ("class A { void m() { class L {} class L {} } }", &["L"][..]),
        ("class A { void m() { class L {} { record L() {} } } }", &["L"]),
        ("class A { void m() { class L {} Runnable r = () -> { class L {} }; } }", &["L"]),
        ("class A { void m() { Runnable r = () -> { class L {} class L {} }; } }", &["L"]),
        ("class A { int f; int f; }", &["f"]),
        ("class A { int f, f; }", &["f"]),
        ("enum E { X, X }", &["X"]),
        ("enum E { X; int X; }", &["X"]),
        ("interface I { int X = 1; int X = 2; }", &["X"]),
        ("record R(int x, int x) {}", &["x"]),
        ("record R(int x) { static int x; }", &["x"]),
        ("class A { Object o = new Object() { int f; int f; }; }", &["f"]),
        ("class A { class B {} interface B {} }", &["B"]),
        ("class A {} class A {}", &["A"]),
        ("class A {} class A {} enum A {}", &["A", "A"]),
        ("import java.util.List; class List {}", &["List"]),
        ("import java.util.List; import java.awt.List; class A {}", &["List"]),
        ("package a; import a.A.B; class A { static class B {} } class B {}", &["B"]),
        ("package a; import b.A; class A {}", &["A"]),
        ("class A { class A {} }", &["A"]),
        ("class A { void m() { class A {} } }", &["A"]),
        ("class A { class B { interface A {} } }", &["A"]),
        ("class A { Object o = new Object() { class A {} }; }", &["A"]),
        ("class A { class A {} class A {} }", &["A", "A"]),
        // A class declared in the scope may reuse a local class's name (JLS 6.4).
        ("class A { void m() { class L {} class M { void n() { class L {} } } } }", &[]),
        ("class A { void m() { class L {} new Object() { class L {} }; } }", &[]),
        ("class A { void m() { { class L {} } { class L {} } } }", &[]),
        ("class A { void m() { class L {} } void n() { class L {} } }", &[]),
        (
            "class A { void m(int k) { switch (k) { case 1: class L {} break; case 2: class L {} } } }",
            &[],
        ),
        ("class A { class L {} void m() { class L {} } }", &[]),
        ("class A { void m() { int L = 0; class L {} } }", &[]),
        ("class A { <T> void m() { class T {} } }", &[]),
        ("class A { int f; void f() {} class f {} }", &[]),
        ("class A { Object o; boolean s = o instanceof String s; }", &[]),
        ("record R(int x) { static boolean b = new Object() instanceof Integer x; }", &[]),
        ("class A { Object o; boolean b = o instanceof String o && o.isEmpty(); }", &[]),
        ("class A { class B {} } class B {}", &[]),
        ("class A { class B { class C {} } class C {} }", &[]),
        ("package a; import a.A; class A {}", &[]),
        ("package a; import a.A; import a.A; class A {}", &[]),
        ("import java.util.List; import java.util.List; class A {}", &[]),
        ("import java.util.List; class A { class List {} }", &[]),
        ("import java.util.*; class List {}", &[]),
        ("import static java.util.Map.Entry; class Entry {}", &[]),
        ("import static java.util.List.of; import static java.util.Set.of; class A {}", &[]),
    ] {
        assert_eq!(redeclared_names_in(source), expected, "{source}");
    }
}

#[test]
fn a_type_parameter_declared_twice_in_one_list_is_an_error() {
    for (source, expected) in [
        ("class A<T, T> {}", &["T"][..]),
        ("class A { <U, U> void m() {} }", &["U"]),
        ("class A { <V, W, V> A() {} }", &["V"]),
        ("interface I<X, X> {}", &["X"]),
        ("record R<T, T>() {}", &["T"]),
        ("class A<T, T, T> {}", &["T", "T"]),
        // A type parameter may shadow an enclosing method's or class's.
        ("class A<T> { <T> void m() {} }", &[]),
        ("class A<T> { <T> A() {} }", &[]),
        ("class A<T> { class B<T> {} }", &[]),
        ("class A { <T> void m() { class L<T> {} interface I<T> {} record R<T>() {} } }", &[]),
        ("class A { <T> void m() { new Object() { <T> void n() {} }; } }", &[]),
        ("class A { <T> void m() {} <T> void n() {} }", &[]),
        ("class A<T> { int T; void T() {} }", &[]),
    ] {
        assert_eq!(redeclared_names_in(source), expected, "{source}");
    }
}

#[test]
fn a_pattern_variable_declared_twice_in_one_condition_is_an_error() {
    for (condition, expected) in [
        ("a instanceof String s || b instanceof Integer s", &["s"][..]),
        ("!(a instanceof String s) && !(b instanceof Integer s)", &["s"]),
        ("(!(a instanceof String s)) && ((!(b instanceof Integer s)))", &["s"]),
        ("(a instanceof String s && c) || b instanceof Integer s", &["s"]),
        ("a instanceof String s || b instanceof Integer s && c", &["s"]),
        ("!(!(a instanceof String s) && !(b instanceof Integer s))", &["s"]),
        ("!(!(a instanceof String s) || c) || b instanceof Integer s", &["s"]),
        ("a instanceof String s ? c : b instanceof Integer s", &["s"]),
        ("a instanceof String s ? c : !(b instanceof Integer s)", &["s"]),
        ("!(a instanceof String s) ? b instanceof Integer s : c", &["s"]),
        ("!(a instanceof String s) ? !(b instanceof Integer s) : c", &["s"]),
        ("c ? a instanceof String s : b instanceof Integer s", &["s"]),
        ("c ? !(a instanceof String s) : !(b instanceof Integer s)", &["s"]),
        ("c ? a instanceof String s : b instanceof Integer s && c", &["s"]),
        ("a instanceof P(int x, int x)", &["x"]),
        ("a instanceof R(Q(int x), int x)", &["x"]),
        ("a instanceof S(int x, Q(int x))", &["x"]),
        ("a instanceof P(int x, int y) || b instanceof Q(int x)", &["x"]),
        ("!(a instanceof P(int x, int y)) && !(b instanceof Q(int x))", &["x"]),
        ("a instanceof String s || b instanceof P(int s, int s)", &["s", "s"]),
        // One variable is in scope at the other (JLS 6.4).
        ("a instanceof String s && b instanceof Integer s", &["s"]),
        ("!(a instanceof String s) || !(b instanceof Integer s)", &["s"]),
        ("a instanceof String s ? b instanceof Integer s : c", &["s"]),
        ("!(a instanceof String s) ? c : b instanceof Integer s", &["s"]),
        // The operands introduce the name differently, or not at all.
        ("!(a instanceof String s) && b instanceof Integer s", &[]),
        ("a instanceof String s || !(b instanceof Integer s)", &[]),
        ("(a instanceof String s || c) || b instanceof Integer s", &[]),
        ("a instanceof String s || (c || b instanceof Integer s)", &[]),
        ("!(a instanceof String s || c) && !(b instanceof Integer s)", &[]),
        ("c ? a instanceof String s : !(b instanceof Integer s)", &[]),
        ("c ? a instanceof String s : (c ? c : b instanceof Integer s)", &[]),
        ("(a instanceof String s) == (b instanceof Integer s)", &[]),
        ("a instanceof P(int _, int _)", &[]),
        ("a instanceof String s && s.isEmpty()", &[]),
        ("!(a instanceof String s) || s.isEmpty()", &[]),
    ] {
        let members = format!("boolean m(Object a, Object b, boolean c) {{ return {condition}; }}");
        assert_eq!(redeclared_names(&members), expected, "{condition}");
    }
    for (members, expected) in [
        (
            "void m(Object o, Object t) { if (o instanceof String s || t instanceof Integer s) {} }",
            &["s"][..],
        ),
        (
            "void m(Object o, Object t) { while (t instanceof String s || o instanceof Q(int s)) {} }",
            &["s"],
        ),
        ("void m(Object o) { switch (o) { case P(int x, int x) -> {} default -> {} } }", &["x"]),
        (
            "void m(Object o, Object t) { switch (o) { case String u when t instanceof String s || t instanceof Integer s -> {} default -> {} } }",
            &["s"],
        ),
        (
            "Predicate<Object> m(Object t) { return o -> o instanceof String s || t instanceof Integer s; }",
            &["s"],
        ),
        ("void m(Object a, Object b) { f(a instanceof String s, b instanceof Integer s); }", &[]),
        (
            "void m(int x) { int x = 0; } boolean n(Object a, Object b) { return a instanceof String s || b instanceof Integer s; }",
            &["x", "s"],
        ),
        (
            "boolean m(Object a, Object b) { String s = \"\"; return a instanceof String s || b instanceof Integer s; }",
            &["s", "s"],
        ),
    ] {
        assert_eq!(redeclared_names(members), expected, "{members}");
    }
}

#[test]
fn a_redeclaration_labels_both_declarations() {
    let source = "class A { int m() { int x = 1; int x = 2; return x; } }";
    let allocator = Allocator::new();
    let diagnostics = build_with_errors(&allocator, source).diagnostics;
    let [diagnostic] = &diagnostics[..] else { panic!("{diagnostics:?}") };
    assert_eq!(diagnostic.message, "Identifier `x` has already been declared");
    assert_eq!(
        label_starts(diagnostic),
        [(24, "`x` has already been declared here"), (35, "It can not be redeclared here")]
    );
    assert_eq!(diagnostic.primary_span(), Span::new(24, 25));
}
