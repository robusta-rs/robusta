use robusta_allocator::Allocator;
use robusta_ast::AstKind;
use robusta_semantic::{SymbolId, SymbolKind};
use robusta_span::{GetSpan, Span};

use crate::util::{build, symbol};

#[test]
fn resolve_pattern_variables_only_where_they_are_definitely_matched() {
    // `pattern n` is the nth pattern variable `s` in source order.
    for (body, expected) in [
        ("if (!(o instanceof String s)) return; use(s);", &["pattern 0"][..]),
        (
            "if (o instanceof String s) use(s); if (o instanceof Integer s) use(s);",
            &["pattern 0", "pattern 1"],
        ),
        (
            "if (o instanceof String s && s.isEmpty()) return; if (p instanceof String s) use(s);",
            &["pattern 0", "pattern 1"],
        ),
        (
            "use(o instanceof String s ? s : p instanceof String s ? s : null);",
            &["pattern 0", "pattern 1"],
        ),
        ("if (o instanceof String s) {} else { use(s); return; } use(s);", &["field", "pattern 0"]),
        ("for (; !(o instanceof String s); ) {} use(s);", &["pattern 0"]),
        ("for (; !(o instanceof String s); ) { if (c) break; } use(s);", &["field"]),
        (
            "for (; o instanceof String s; use(s)) use(s); use(s);",
            &["pattern 0", "pattern 0", "field"],
        ),
        ("while (!(o instanceof String s)) {} use(s);", &["pattern 0"]),
        ("while (!(o instanceof String s)) { if (c) break; } use(s);", &["field"]),
        ("while (o instanceof String s) use(s); use(s);", &["pattern 0", "field"]),
        ("do {} while (!(o instanceof String s)); use(s);", &["pattern 0"]),
        // JLS 6.3.2.4 ends the scope of a variable that a `do` body introduces
        // with the body, but javac keeps it in the block around the `do`.
        (
            "do if (!(o instanceof String s)) return; while (use(s)); use(s);",
            &["field or pattern 0", "field or pattern 0"],
        ),
        (
            "do while (!(o instanceof String s)) {} while (use(s)); use(s);",
            &["field or pattern 0", "field or pattern 0"],
        ),
        (
            "do for (; !(o instanceof String s); ) {} while (use(s)); use(s);",
            &["field or pattern 0", "field or pattern 0"],
        ),
        (
            "do l: if (!(o instanceof String s)) return; while (use(s)); use(s);",
            &["field or pattern 0", "field or pattern 0"],
        ),
        (
            "do do if (!(o instanceof String s)) return; while (use(s)); while (use(s)); use(s);",
            &["field or pattern 0", "field or pattern 0", "field or pattern 0"],
        ),
        (
            "l: do if (!(o instanceof String s)) { if (c) break l; return; } while (c); use(s);",
            &["field or pattern 0"],
        ),
        (
            "l: do while (!(o instanceof String s)) { break l; } while (c); use(s);",
            &["field or pattern 0"],
        ),
        (
            "if (c) do if (!(o instanceof String s)) return; while (use(s)); use(s);",
            &["field or pattern 0", "field"],
        ),
        (
            "do if (o instanceof String s) use(s); else return; while (c); use(s);",
            &["pattern 0", "field or pattern 0"],
        ),
        (
            "do if (o instanceof String s) use(s); else run(); while (c); use(s);",
            &["pattern 0", "field"],
        ),
        (
            "do if (o instanceof String s) continue; else return; while (use(s)); use(s);",
            &["field", "field"],
        ),
        (
            "do if (!(o instanceof String s)) { while (ext) {} } while (c); use(s);",
            &["field or pattern 0"],
        ),
        (
            "do { if (!(o instanceof String s)) return; } while (use(s)); use(s);",
            &["field", "field"],
        ),
        (
            "do if (!(o instanceof String s)) return; while (c); String s = \"\"; use(s);",
            &["local"],
        ),
        // JLS 6.3.2.7 does not let a variable past a label that a `break`
        // exits to. javac 17 does where an `if` introduces it.
        ("l: if (!(o instanceof String s)) { if (c) break l; return; } use(s);", &["field"]),
        (
            "l: if (o instanceof String s) { use(s); if (c) break l; } else return; use(s);",
            &["pattern 0", "field"],
        ),
        ("l: m: if (!(o instanceof String s)) { if (c) break m; break l; } use(s);", &["field"]),
        (
            "do l: if (!(o instanceof String s)) { if (c) break l; return; } while (use(s)); use(s);",
            &["field", "field"],
        ),
        (
            "if (c) l: if (o instanceof String s) { use(s); if (c) break l; } else return; use(s);",
            &["pattern 0", "field"],
        ),
        ("l: if (!(o instanceof String s)) { if (c) break l; run(); } use(s);", &["field"]),
        (
            "l: if (!(o instanceof String s)) { if (c) break l; return; } \
             if (!(p instanceof String s)) return; use(s);",
            &["pattern 1"],
        ),
        ("l: while (!(o instanceof String s)) { break l; } use(s);", &["field"]),
        ("l: while (!(o instanceof String s)) { for (;;) break; } use(s);", &["pattern 0"]),
        // JLS 6.3.2.3 keeps a variable out only where the target of a `break` is
        // the loop that introduces it. javac 17 also does where the target is a
        // statement around the loop or a `switch` in its body.
        ("l: { while (!(o instanceof String s)) { if (c) break l; } use(s); }", &["pattern 0"]),
        ("l: { for (; !(o instanceof String s); ) { for (;;) break l; } use(s); }", &["pattern 0"]),
        ("l: { do { if (c) break l; } while (!(o instanceof String s)); use(s); }", &["pattern 0"]),
        ("l: { m: while (!(o instanceof String s)) { if (c) break l; } use(s); }", &["pattern 0"]),
        ("l: { if (c) while (!(o instanceof String s)) { break l; } use(s); }", &["field"]),
        (
            "while (!(o instanceof String s)) { switch (n) { case 1: break; } } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { while (c) { switch (n) { case 1: break; } } } use(s);",
            &["pattern 0"],
        ),
        // javac 17 ends a `switch` rule that can complete normally with a `break`.
        (
            "while (!(o instanceof String s)) { switch (n) { case 1 -> run(); } } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { switch (n) { case 1 -> { while (ext) {} } } } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { switch (n) { case 1 -> { return; } default -> throw new Error(); } } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { int z = switch (n) { default -> n; }; } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { k: switch (n) { case 1: break k; } } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { switch (n) { case 1: while (c) break; } } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { Runnable r = () -> { switch (n) { case 1: break; } }; } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { while (c) { Runnable r = () -> { switch (n) { case 1: break; } }; } } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { new Object() { void g() { switch (n) { case 1: break; } } }; } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { class L { void g() { switch (n) { case 1: break; } } } } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { while (test(() -> { switch (n) { case 1: break; } })) {} } use(s);",
            &["pattern 0"],
        ),
        (
            "while (!(o instanceof String s)) { for (; c; test(() -> { switch (n) { case 1: break; } })) {} } use(s);",
            &["pattern 0"],
        ),
        (
            "l: { while (!(o instanceof String s)) { new Object() { void g() { l: while (c) break l; } }; } use(s); }",
            &["pattern 0"],
        ),
        (
            "l: { while (!(o instanceof String s)) { new Object() { void g() { l: while (c) break l; } }; if (c) break l; } use(s); }",
            &["pattern 0"],
        ),
        (
            "l: for (;;) { while (!(o instanceof String s)) { if (c) continue l; } use(s); }",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s) || s.isEmpty()) return; use(s);",
            &["pattern 0", "pattern 0"],
        ),
        (
            "if (o instanceof String s && s.isEmpty()) use(s); else use(s);",
            &["pattern 0", "pattern 0", "field"],
        ),
        ("use(o instanceof String s ? s : s);", &["pattern 0", "field"]),
        ("use(!(o instanceof String s) ? s : s);", &["field", "pattern 0"]),
        ("if (!(o instanceof String s)) { use(s); } use(s);", &["field", "field"]),
        ("if (c) if (o instanceof String s) use(s); else run(); use(s);", &["pattern 0", "field"]),
        (
            "if (!(o instanceof String s)) { throw new Error(); } else { use(s); } use(s);",
            &["pattern 0", "pattern 0"],
        ),
        ("if (!(o instanceof String s)) { while (true) {} } use(s);", &["pattern 0"]),
        ("if (!(o instanceof String s)) { while (true) { break; } } use(s);", &["field"]),
        (r"if (!(o instanceof String s)) { while (\u0074rue) {} } use(s);", &["pattern 0"]),
        (r"if (!(o instanceof String s)) { while (\u0066alse) {} } use(s);", &["field"]),
        (
            "final boolean t = true; if (!(o instanceof String s)) { while (t) {} } use(s);",
            &["pattern 0"],
        ),
        ("if (!(o instanceof String s)) { do {} while (false); } use(s);", &["field"]),
        ("if (!(o instanceof String s)) { while (c) {} } use(s);", &["field"]),
        ("if (!(o instanceof String s)) { while (flag) {} } use(s);", &["field"]),
        ("if (!(o instanceof String s)) { while (ON) {} } use(s);", &["pattern 0"]),
        ("if (!(o instanceof String s)) { do {} while (!CHAIN); } use(s);", &["field"]),
        ("final boolean t = c; if (!(o instanceof String s)) { while (t) {} } use(s);", &["field"]),
        (
            "final Boolean t = true; if (!(o instanceof String s)) { while (t) {} } use(s);",
            &["field"],
        ),
        (
            "final var t = true; if (!(o instanceof String s)) { for (; t; ) {} } use(s);",
            &["pattern 0"],
        ),
        (
            "interface K { boolean c = true; } new K() { void g(Object o) { \
             if (!(o instanceof String s)) { while (c) {} } use(s); } };",
            &["field or pattern 0"],
        ),
        (
            "interface K { boolean T = true; default void g(Object o) { \
             if (!(o instanceof String s)) { while (T) {} } use(s); } }",
            &["pattern 0"],
        ),
        (
            "class L { void g(Object o) { \
             if (!(o instanceof String s)) { while (c) {} } use(s); } }",
            &["field"],
        ),
        (
            "if (!(p instanceof Boolean ON)) return; if (!(o instanceof String s)) { while (ON) {} } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { if (!(p instanceof Boolean ON)) return; while (ON) {} } use(s);",
            &["field"],
        ),
        (
            "if (!(p instanceof Boolean ON)) { while (c) {} } if (!(o instanceof String s)) { while (ON) {} } use(s);",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { if (!(p instanceof Boolean ON)) { while (c) {} } while (ON) {} } use(s);",
            &["pattern 0"],
        ),
        (
            "if (o instanceof String s) { while (c) use(s); } else { return; } use(s);",
            &["pattern 0", "pattern 0"],
        ),
        ("if (!(o instanceof String s)) { try { return; } finally {} } use(s);", &["pattern 0"]),
        ("if (!(o instanceof String s)) { do continue; while (o != null); } use(s);", &["field"]),
        (
            "if (!(o instanceof String s)) { try { return; } catch (Error e) {} } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { while (true) { try { break; } finally { return; } } } use(s);",
            &["pattern 0"],
        ),
        // JLS 14.22 lets a jump out of a `catch` block exit through an abrupt
        // `finally` block, but javac stops it there.
        (
            "if (!(o instanceof String s)) { while (true) { \
             try { throw new Error(); } catch (Error e) { break; } finally { return; } } } use(s);",
            &["field or pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { l: while (true) { \
             try { throw new Error(); } catch (Error e) { break l; } finally { return; } } } use(s);",
            &["field or pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { do { \
             try { throw new Error(); } catch (Error e) { continue; } finally { return; } \
             } while (o != null); } use(s);",
            &["field or pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { switch (p.hashCode()) { case 1: \
             try { throw new Error(); } catch (Error e) { break; } finally { return; } \
             default: return; } } use(s);",
            &["field or pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { while (true) { \
             try { throw new Error(); } catch (Error e) { break; } finally {} } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { while (true) { try {} finally { break; } } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { while (true) { try { \
             try { throw new Error(); } catch (Error e) { break; } } finally { return; } } } use(s);",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { l: do continue l; while (o != null); } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { l: do continue l; while (true); } use(s);",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { l: while (true) { switch (n) { case 1 -> { break l; } } } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { l: while (true) { switch (n) { case 1: break l; } } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { while (true) { switch (n) { case 1 -> { break; } } } } use(s);",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { while (true) { switch (n) { case 1: break; } } } use(s);",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { switch (c ? 1 : 2) { case 1 -> { return; } } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { switch (c ? 1 : 2) { case ONE -> { return; } } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { switch (c ? 1 : 2) { case 1: return; default: throw new Error(); } } use(s);",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { switch (c ? 1 : 2) { case 1: return; default: break; } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { switch (p) { case String t -> { return; } case Object t -> { return; } } } use(s);",
            &["pattern 0"],
        ),
        ("if (!(o instanceof String s)) { switch (c ? 1 : 2) {} } use(s);", &["field"]),
        (
            "if (!(o instanceof String s)) { switch (n) { case Integer.MAX_VALUE -> throw new Error(); } } use(s);",
            &["field or pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { switch (n) { case MAX -> throw new Error(); } } use(s);",
            &["field or pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { switch (p) { case E.A -> { return; } } } use(s);",
            &["field or pattern 0"],
        ),
        ("if (!(o instanceof String s)) { while (A.on) {} } use(s);", &["field or pattern 0"]),
        ("if (!(o instanceof String s)) { while (ext) {} } use(s);", &["field or pattern 0"]),
        ("if (!(o instanceof String s)) { while (ext) {} } String s = \"\"; use(s);", &["local"]),
        (
            "if (!(o instanceof String s)) { while (ext) {} } if (!(p instanceof Integer s)) return; use(s);",
            &["pattern 1"],
        ),
        (
            "if (!(p instanceof Boolean ON)) { while (ext) {} } if (!(o instanceof String s)) { while (ON) {} } use(s);",
            &["field or pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { if (!(p instanceof Integer i)) { \
             if (!(p instanceof Boolean ON)) { while (ext) {} } while (ON) {} } \
             else { throw new Error(); } } use(s);",
            &["field or pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { switch (c ? 1 : 2) { case 1: return; } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { switch (c ? 1 : 2) { case 1: return; default: run(); } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { switch (p) { case String t -> run(); case Object t -> { return; } } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { switch (p) { case String t -> { run(); } case Object t -> { return; } } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { switch (p) { case String t -> { break; } case Object t -> { return; } } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) { switch (p) { case String t -> throw new Error(); case Object t -> { return; } } } use(s);",
            &["pattern 0"],
        ),
        // javac lets a `break` leave a switch expression for a `switch` statement.
        (
            "if (!(o instanceof String s)) switch (n) { default: int z = switch (n) { default -> { if (c) break; yield 1; } }; return; } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) switch (n) { default -> throw switch (n) { default -> { if (c) break; yield new Error(); } }; } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) switch (n) { default: while (switch (n) { default -> { if (c) break; yield true; } }) {} return; } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) switch (n) { default: switch (switch (n) { default -> { if (c) break; yield 1; } }) { default: return; } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) switch (n) { default: try (var r = switch (n) { default -> { if (c) break; yield p; } }) { return; } } use(s);",
            &["field"],
        ),
        (
            "if (!(o instanceof String s)) switch (n) { default: try { n = switch (n) { default -> { if (c) break; yield 1; } }; } finally { return; } } use(s);",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) switch (n) { default: int z = switch (n) { default -> { while (true) { if (c) break; } yield 1; } }; return; } use(s);",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) switch (n) { default: switch (n) { default: int z = switch (n) { default -> { if (c) break; yield 1; } }; } return; } use(s);",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) switch (p) { case String t when switch (n) { default -> { if (c) break; yield true; } } -> { return; } default -> { return; } } use(s);",
            &["pattern 0"],
        ),
        (
            "if (!(o instanceof String s)) { l: while (true) { interface L { default void g() { l: while (true) { break l; } } } } } use(s);",
            &["pattern 0"],
        ),
        ("if (!(o instanceof Box(String s))) return; use(s);", &["pattern 0"]),
        ("if (o instanceof String s) use(s); String s = \"\"; use(s);", &["pattern 0", "local"]),
        ("run(() -> o instanceof String s && s.isEmpty()); use(s);", &["pattern 0", "field"]),
        (
            "switch (o) { case String s when s.isEmpty() -> use(s); default -> use(s); }",
            &["pattern 0", "pattern 0", "field"],
        ),
        (
            "switch (o) { case String t when p instanceof Integer s -> use(s); default -> use(s); }",
            &["pattern 0", "field"],
        ),
        (
            "switch (o) { case String t: if (!(p instanceof Integer s)) break; use(s); default: use(s); }",
            &["pattern 0", "field"],
        ),
        (
            "switch (c ? 1 : 2) { case 1: case 2: if (!(p instanceof Integer s)) break; use(s); default: use(s); }",
            &["pattern 0", "field"],
        ),
        (
            "switch (s.length()) { case 1: String s; break; default: s = \"\"; use(s); } use(s);",
            &["field", "local", "local", "field"],
        ),
        (
            "use(switch (c ? 1 : 2) { case 1: String s = \"\"; yield s; default: s = \"\"; yield s; });",
            &["local", "local", "local"],
        ),
    ] {
        let source = format!(
            "class A {{ String s; void f(Object o, Object p, boolean c) {{ {body} }} \
             boolean flag, on; static final boolean ON = true, CHAIN = ON; static final int ONE = 1; }}"
        );
        let allocator = Allocator::new();
        let semantic = build(&allocator, &source);
        let scoping = semantic.scoping();

        let patterns: Vec<SymbolId> = scoping
            .symbols_enumerated()
            .filter(|(_, symbol)| symbol.kind() == SymbolKind::PatternVariable)
            .filter(|(_, symbol)| symbol.name() == "s")
            .map(|(symbol_id, _)| symbol_id)
            .collect();
        let describe = |symbol_id: Option<SymbolId>| match symbol_id {
            Some(id) if scoping.symbol(id).kind() == SymbolKind::Field => "field".to_string(),
            Some(id) if scoping.symbol(id).kind() == SymbolKind::LocalVariable => {
                "local".to_string()
            }
            Some(id) => {
                let index = patterns.iter().position(|&pattern| pattern == id).unwrap();
                format!("pattern {index}")
            }
            None => "none".to_string(),
        };
        let resolved: Vec<String> = scoping
            .references()
            .iter()
            .filter(|reference| reference.name() == "s")
            .map(|reference| match reference.possible_symbol_id() {
                Some(possible) => {
                    format!("{} or {}", describe(reference.symbol_id()), describe(Some(possible)))
                }
                None => describe(reference.symbol_id()),
            })
            .collect();
        assert_eq!(resolved, expected, "{body}");
        // A name that may refer to either of two bindings is a use of both.
        for reference in scoping.references() {
            for id in [reference.symbol_id(), reference.possible_symbol_id()].into_iter().flatten()
            {
                assert!(
                    scoping.references_for_symbol(id).any(|it| it.span() == reference.span()),
                    "{body}"
                );
            }
        }
    }
}

#[test]
fn constant_chains_end_in_code_that_does_not_compile() {
    let allocator = Allocator::new();
    let source = "class A { static final boolean X = Y, Y = X, Z = Z; void f(Object o) { \
         if (!(o instanceof String s)) { while (X || Z) {} } use(s); } }";
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();
    let read = scoping.references().iter().rfind(|reference| reference.name() == "s").unwrap();
    assert_eq!(
        read.possible_symbol_id().map(|id| scoping.symbol(id).kind()),
        Some(SymbolKind::PatternVariable)
    );
}

#[test]
fn a_pattern_variable_after_a_basic_for_binds_in_the_enclosing_block() {
    let allocator = Allocator::new();
    let source = "class A { void f(Object o) { for (; !(o instanceof String s); ) {} use(s); } }";
    let semantic = build(&allocator, source);
    let scoping = semantic.scoping();

    let (pattern_id, pattern) = symbol(scoping, SymbolKind::PatternVariable, "s");
    let nodes = semantic.nodes();
    let (body_id, body) = nodes
        .iter_enumerated()
        .find(|(_, node)| matches!(node.kind(), AstKind::Block(_)))
        .expect("method body");
    let for_statement = nodes
        .iter()
        .find(|node| matches!(node.kind(), AstKind::ForStatement(_)))
        .expect("for statement");
    assert_eq!(scoping.scope(pattern.scope_id()).owner_node_id(), body_id);
    assert_eq!(
        scoping.symbol_parts(pattern_id),
        &[Span::new(for_statement.kind().span().end, body.kind().span().end)]
    );
}
