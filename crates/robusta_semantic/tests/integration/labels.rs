use robusta_allocator::Allocator;
use robusta_diagnostics::RobustaDiagnostic;

use crate::util::{build_with_errors, label_starts};

/// The errors `members` makes, in the order they are found.
fn diagnostics(members: &str) -> Vec<RobustaDiagnostic> {
    let allocator = Allocator::new();
    let source = format!("class A {{ {members} }}");
    build_with_errors(&allocator, &source).diagnostics
}

/// The messages of the errors `members` makes.
fn errors(members: &str) -> Vec<String> {
    diagnostics(members).iter().map(|diagnostic| diagnostic.message.to_string()).collect()
}

#[test]
fn a_label_used_again_inside_its_statement_is_an_error() {
    let redeclared = "Label `a` has already been declared";
    for members in [
        "void m() { a: while (true) { a: while (true) {} } }",
        "void m() { a: b: a: {} }",
        "void m() { a: while (true) { Runnable r = () -> { a: for (;;) {} }; } }",
        "int m(int x) { a: { return switch (x) { default -> { a: {} yield 1; } }; } }",
        "void m() { a: while (true) { class L { void n() { a: {} } } Runnable r = () -> { a: {} }; } }",
    ] {
        assert_eq!(errors(members), [redeclared], "{members}");
    }
    for members in [
        "void m() { a: {} a: {} }",
        "void m() { a: { b: {} } b: { a: {} } }",
        "void m() { a: {} } void n() { a: {} }",
        "void m() { a: while (true) { new Object() { void n() { a: { break a; } } }; } }",
        "void m() { a: while (true) { class L { void n() { a: {} } } } }",
        "void m() { a: while (true) { class L { Runnable r = () -> { a: {} }; } } }",
        "void m() { a: while (true) { record R() { void n() { a: {} } } } }",
        "void m() { a: while (true) { interface I { default void n() { a: {} } } } }",
        "void m() { a: while (true) { enum E { X { void n() { a: {} } }; void n() { a: {} } } } }",
    ] {
        assert_eq!(errors(members), [""; 0], "{members}");
    }
}

#[test]
fn a_break_or_continue_needs_a_target_in_its_body() {
    for (members, expected) in [
        ("void m() { break; }", "Illegal break statement"),
        ("A() { break; }", "Illegal break statement"),
        ("static { break; }", "Illegal break statement"),
        ("void m() { while (true) { break b; } }", "Use of undefined label"),
        (
            "void m() { a: while (true) { class L { void n() { b: { break a; } } } } }",
            "Use of undefined label",
        ),
        ("void m() { while (true) { Runnable r = () -> { break; }; } }", "Illegal break statement"),
        (
            "void m() { a: while (true) { Runnable r = () -> { break a; }; } }",
            "Jump target cannot cross a lambda body or switch expression",
        ),
        (
            "int m(int x) { while (true) { return switch (x) { default -> { break; } }; } }",
            "Illegal break statement",
        ),
        ("int f = switch (1) { default -> { break; } };", "Illegal break statement"),
        ("} @B(switch (1) { default -> { break; } }) class C {", "Illegal break statement"),
        (
            "void m(int x) { switch (switch (x) { default -> { break; } }) {} }",
            "Illegal break statement",
        ),
        (
            "void m(int x) { switch (x) { default: while (true) { x = switch (x) { default -> { break; } }; } } }",
            "Illegal break statement",
        ),
        (
            "void m(int x) { switch (x) { default: for (;; x = switch (x) { default -> { break; } }) {} } }",
            "Illegal break statement",
        ),
        (
            "void m(int x) { switch (x) { default: Runnable r = () -> { int y = switch (1) { default -> { break; } }; }; } }",
            "Illegal break statement",
        ),
        (
            "void m(int x) { switch (x) { default: new Object() { int y = switch (1) { default -> { break; } }; }; } }",
            "Illegal break statement",
        ),
        (
            "void m(int x) { a: switch (x) { default: x = switch (x) { default -> { break a; } }; } }",
            "Jump target cannot cross a lambda body or switch expression",
        ),
        (
            "void m() { continue; }",
            "Illegal continue statement: no surrounding iteration statement",
        ),
        (
            "void m(int x) { switch (x) { default: continue; } }",
            "Illegal continue statement: no surrounding iteration statement",
        ),
        (
            "int m(int x) { a: while (true) { return switch (x) { default -> { continue a; } }; } }",
            "Jump target cannot cross a lambda body or switch expression",
        ),
        ("void m() { a: { continue a; } }", NOT_A_LOOP),
        ("void m() { a: if (true) { continue a; } }", NOT_A_LOOP),
        ("void m() { a: b: while (true) { continue a; } }", NOT_A_LOOP),
    ] {
        assert_eq!(errors(members), [expected], "{members}");
    }
}

const NOT_A_LOOP: &str = "A `continue` statement can only jump to a label of an enclosing `for`, `while` or `do` statement";

#[test]
fn a_break_or_continue_with_a_target_is_not_an_error() {
    for members in [
        "void m() { a: { break a; } }",
        "void m() { a: while (true) { continue a; } }",
        "void m() { a: b: while (true) { continue b; } }",
        "void m() { a: for (;;) { { continue a; } } }",
        "void m(int[] xs) { a: for (int x : xs) { b: { break a; } } }",
        "void m() { do { continue; } while (true); }",
        "void m(int x) { switch (x) { default: break; } }",
        "void m(int x) { switch (x) { default -> { break; } } }",
        "void m(int x) { while (true) { switch (x) { default: continue; } } }",
        "int m(int x) { return switch (x) { default -> { switch (x) { default: break; } yield 1; } }; }",
        "void m(int x) { switch (x) { default: x = switch (x) { case 1: break; default: yield 1; }; } }",
        "void m(int x) { switch (x) { default -> { x = switch (x) { case 1: break; default: yield 1; }; } } }",
        "void m(int x) { switch (x) { default -> throw switch (x) { case 1: break; default: yield new Error(); }; } }",
        "void m(Object o) { switch (o) { case String s when switch (1) { case 1: break; default: yield true; } -> {} default -> {} } }",
        "void m(int x) { switch (x) { default: switch (switch (x) { case 1: break; default: yield 1; }) {} } }",
        "void m(int x) { switch (x) { default: while (switch (x) { case 1: break; default: yield true; }) {} } }",
        "void m(int x) { switch (x) { default: do {} while (switch (x) { case 1: break; default: yield true; }); } }",
        "void m(int x) { switch (x) { default: for (; switch (x) { case 1: break; default: yield true; }; ) {} } }",
        "void m(int x) { switch (x) { default: for (int i : switch (x) { case 1: break; default: yield new int[1]; }) {} } }",
        "void m(int x) { while (true) { switch (x) { default: x = switch (x) { case 1: break; default: yield 1; }; } } }",
        "void m() { while (true) { Runnable r = () -> { while (true) { break; } }; } }",
        "void m() { a: while (true) { new Object() { void n() { b: while (true) { break b; } } }; } }",
    ] {
        assert_eq!(errors(members), [""; 0], "{members}");
    }
}

#[test]
fn an_undefined_label_suggests_the_closest_label_in_reach() {
    for (members, expected) in [
        ("void m() { outer: while (true) { continue outr; } }", Some("Did you mean 'outer'?")),
        ("void m() { outer: while (true) { break outr; } }", Some("Did you mean 'outer'?")),
        (
            "void m() { outer: while (true) { router: while (true) { break oute; } } }",
            Some("Did you mean 'outer'?"),
        ),
        ("void m() { outer: while (true) { break inner; } }", None),
        ("void m() { while (true) { continue outr; } }", None),
        ("void m() { outer: {} while (true) { break outr; } }", None),
        ("void m() { outer: while (true) { class L { void n() { break outr; } } } }", None),
        ("void m() { outer: while (true) { class L { L() { break outr; } } } }", None),
        ("void m() { outer: while (true) { new Object() { { break outr; } }; } }", None),
        ("void m() { outer: while (true) { Runnable r = () -> { break outr; }; } }", None),
        (
            "int m(int x) { outer: while (true) { return switch (x) { default -> { break outr; } }; } }",
            None,
        ),
    ] {
        let diagnostics = diagnostics(members);
        let [diagnostic] = &diagnostics[..] else { panic!("{members}: {diagnostics:?}") };
        assert_eq!(diagnostic.help.as_deref(), expected, "{members}");
    }
}

#[test]
fn a_label_error_labels_both_labels() {
    let source = "class A { void m() { a: while (true) { a: {} } } }";
    let allocator = Allocator::new();
    let diagnostics = build_with_errors(&allocator, source).diagnostics;
    let [diagnostic] = &diagnostics[..] else { panic!("{diagnostics:?}") };
    assert_eq!(
        label_starts(diagnostic),
        [(21, "`a` has already been declared here"), (39, "It can not be redeclared here")]
    );
}
