use robusta_ast::{AstKind, MethodResult};
use robusta_cfg::{BlockNodeId, EdgeType, InstructionKind, graph::visit::EdgeRef};
use robusta_diagnostics::RobustaDiagnostic;
use robusta_macros::declare_robusta_lint;
use robusta_semantic::{AstNode, AstNodes, NodeId, block_can_complete_normally};
use robusta_span::Span;
use rustc_hash::FxHashSet;

use crate::fixer::{RuleFix, RuleFixer};
use crate::utils::{removal_span, replace_delimiters};
use crate::{LintContext, Rule};

fn redundant_return_diagnostic(span: Span) -> RobustaDiagnostic {
    RobustaDiagnostic::warn("the trailing return is redundant")
        .with_help("Remove the trailing `return` statement.")
        .with_label(span)
}

#[derive(Debug, Default, Clone)]
pub struct RedundantReturn;

declare_robusta_lint!(
    /// Reports a `return;` that ends its method, constructor, or lambda body.
    ///
    /// Falling through from the return leaves every enclosing statement
    /// without running anything it skips:
    /// `void f() { if (ready) { g(); return; } }` is `void f() { if (ready) { g(); } }`.
    ///
    /// A `break` on the way out does not keep the return: what runs at its
    /// target decides. Any other statement keeps it, and so do another round
    /// of a loop and a later `case` or `default` label, which falling through
    /// would reach. A return in a `finally` block is kept, since it discards a
    /// pending exception.
    ///
    /// The return transfers control exactly where falling off the end of the
    /// body does (JLS §14.17). With it, a lambda block is void-compatible and
    /// not value-compatible (JLS §15.27.2), and stays so without it if the
    /// block can then complete normally. Only a `finally` block that cannot
    /// complete normally could prevent that, so a lambda also keeps a return
    /// that runs a `finally` block not known to complete normally.
    RedundantReturn,
    pedantic,
    fix,
    version = "0.1.0",
    short_description = "Reports a no-value return that ends a void method, constructor, or void-compatible lambda block.",
);

impl Rule for RedundantReturn {
    fn run(&self, node: &AstNode<'_>, context: &LintContext<'_, '_>) {
        let AstKind::ReturnStatement(statement) = node.kind() else {
            return;
        };
        if statement.value.is_some()
            || is_in_finally_block(context.nodes(), node.id())
            || !can_end_body(context.nodes(), node.id())
            || has_reachable_code_after(context, node.id())
        {
            return;
        }

        // An `if` branch or a labeled statement needs a statement in its place.
        let needs_block = !matches!(
            context.nodes().parent_kind(node.id()),
            AstKind::Block(_) | AstKind::SwitchCase(_)
        );
        let comments = context.has_comments_between(statement.span);
        context.diagnostic_with_fix(redundant_return_diagnostic(statement.span), |fixer| {
            build_fix(fixer, statement.span, needs_block, comments)
        });
    }
}

/// Whether the return at `id` ends the body of a void method, constructor, or
/// lambda that stays compatible with the same target types without it.
fn can_end_body(nodes: &AstNodes<'_>, id: NodeId) -> bool {
    let mut finally_completes = true;
    for kind in nodes.ancestor_kinds(id) {
        match kind {
            AstKind::TryStatement(statement) => {
                finally_completes = finally_completes
                    && statement
                        .finally_block
                        .as_ref()
                        .is_none_or(|block| block_can_complete_normally(&block.statements));
            }
            // A no-value return in a non-void method is invalid Java, so the
            // declared type decides the case without resolving anything.
            AstKind::MethodDeclaration(method) => {
                return matches!(method.return_type, MethodResult::Void(_));
            }
            AstKind::ConstructorDeclaration(_) => return true,
            AstKind::LambdaExpression(_) => return finally_completes,
            // A return cannot leave any of these (JLS §14.17, §15.28.1).
            AstKind::SwitchExpression(_)
            | AstKind::InitializerBlock(_)
            | AstKind::CompactConstructorDeclaration(_) => return false,
            _ => {}
        }
    }
    false
}

// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_linter/src/rules/eslint/no_useless_return.rs
/// Whether falling through from the return at `id` would run anything the
/// return skips, except a `break`.
fn has_reachable_code_after(context: &LintContext<'_, '_>, id: NodeId) -> bool {
    let nodes = context.nodes();
    let graph = context.cfg().graph();
    let successors = |block_id: BlockNodeId, follows: fn(&EdgeType) -> bool| {
        graph.edges(block_id).filter(move |edge| follows(edge.weight())).map(|edge| edge.target())
    };

    let mut stack: Vec<_> = successors(nodes.cfg_id(id), is_unreachable).collect();
    let mut visited = FxHashSet::default();
    while let Some(block_id) = stack.pop() {
        if !visited.insert(block_id) {
            continue;
        }

        let mut follows: fn(&EdgeType) -> bool = is_continuation;
        for instruction in context.cfg().basic_block(block_id).instructions() {
            // The return runs the `finally` blocks on its way too.
            let in_finally = instruction.node_id.is_some_and(|id| is_in_finally_block(nodes, id));
            match instruction.kind {
                InstructionKind::Unreachable | InstructionKind::ImplicitReturn => {}
                InstructionKind::Break(_) if !in_finally => follows = is_jump,
                // What follows the `finally` block decides, not where a jump in it leads.
                InstructionKind::Break(_)
                | InstructionKind::Continue(_)
                | InstructionKind::Return
                | InstructionKind::Throw
                    if in_finally =>
                {
                    follows = is_unreachable;
                }
                _ if in_finally => {}
                _ => return true,
            }
        }

        let len = stack.len();
        stack.extend(successors(block_id, follows));
        // Only the end of a `try` block or `catch` clause has no other way on than its
        // `finally` block.
        if stack.len() == len {
            stack.extend(successors(block_id, |edge| matches!(edge, EdgeType::Finalize)));
        }
    }
    false
}

const fn is_continuation(edge: &EdgeType) -> bool {
    matches!(
        edge,
        EdgeType::Normal
            | EdgeType::Jump
            | EdgeType::Backedge
            | EdgeType::Join
            | EdgeType::Unreachable
    )
}

const fn is_jump(edge: &EdgeType) -> bool {
    matches!(edge, EdgeType::Jump)
}

const fn is_unreachable(edge: &EdgeType) -> bool {
    matches!(edge, EdgeType::Unreachable)
}

/// Whether the node at `id` is a `finally` block, or in one of the same body.
fn is_in_finally_block(nodes: &AstNodes<'_>, id: NodeId) -> bool {
    let mut child_id = id;
    for (ancestor_id, ancestor) in nodes.ancestors_enumerated(id) {
        match ancestor.kind() {
            AstKind::TryStatement(statement)
                if statement
                    .finally_block
                    .as_ref()
                    .is_some_and(|block| block.node_id() == child_id) =>
            {
                return true;
            }
            AstKind::MethodDeclaration(_)
            | AstKind::ConstructorDeclaration(_)
            | AstKind::LambdaExpression(_) => return false,
            _ => {}
        }
        child_id = ancestor_id;
    }
    false
}

/// Drop the `return` and its `;`, keeping whatever was written between them,
/// in a block when `needs_block`. With no block needed and only whitespace
/// between them, the whole statement goes, with its lines when nothing else is
/// on them.
///
/// A no-value return holds no expression, so its span runs from the keyword
/// through the semicolon and deleting it whole would delete any comment inside
/// it. Splicing the interior back instead keeps those bytes exactly as written
/// — including the line terminator that ends a trailing `//` comment.
fn build_fix(fixer: RuleFixer<'_>, statement: Span, needs_block: bool, comments: bool) -> RuleFix {
    if !needs_block && !comments {
        return fixer.delete_range(removal_span(fixer.source_text(), statement));
    }
    let replacements = if needs_block { ["{", "}"] } else { ["", ""] };
    replace_delimiters(fixer, statement, ["return", ";"], replacements)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tester::Tester;

    fn tester() -> Tester {
        Tester::new(RedundantReturn::NAME)
    }

    #[test]
    fn removes_a_trailing_return_from_every_owner() {
        let source = "class A { \
             A() { init(); return; } \
             void f() { g(); return; } \
             void empty() { return; } \
             void lambda() { run(() -> { g(); return; }); } \
             }";

        let report = tester().fixes(
            source,
            "class A { \
             A() { init(); } \
             void f() { g(); } \
             void empty() { } \
             void lambda() { run(() -> { g(); }); } \
             }",
        );

        insta::assert_snapshot!(report, @r#"
        1:25: warning[redundant-return]: the trailing return is redundant ("return;")
        1:51: warning[redundant-return]: the trailing return is redundant ("return;")
        1:76: warning[redundant-return]: the trailing return is redundant ("return;")
        1:119: warning[redundant-return]: the trailing return is redundant ("return;")
        "#);
    }

    #[test]
    fn removes_a_nested_return_that_ends_the_body() {
        let source = "class A { \
             void branch(boolean dirty) { if (dirty) { flush(); return; } } \
             void otherwise(boolean dirty) { if (dirty) { flush(); } else { return; } } \
             void group(int mode) { switch (mode) { case 1: flush(); break; default: reload(); return; } } \
             void rule(int mode) { switch (mode) { case 1 -> { return; } default -> flush(); } } \
             void attempt() { try { flush(); return; } catch (Exception e) { log(e); } } \
             void caught() { try { flush(); } catch (Exception e) { log(e); return; } } \
             void cleanup() { try (Lock lock = lock()) { flush(); return; } finally { unlock(); } } \
             void lambda() { run(() -> { try { flush(); return; } finally { if (ready()) { unlock(); } } }); } \
             void guarded() { synchronized (this) { flush(); return; } } \
             void labeled() { done: { flush(); return; } } \
             void nested() { { { return; } } } \
             }";

        tester().fixes(
            source,
            "class A { \
             void branch(boolean dirty) { if (dirty) { flush(); } } \
             void otherwise(boolean dirty) { if (dirty) { flush(); } else { } } \
             void group(int mode) { switch (mode) { case 1: flush(); break; default: reload(); } } \
             void rule(int mode) { switch (mode) { case 1 -> { } default -> flush(); } } \
             void attempt() { try { flush(); } catch (Exception e) { log(e); } } \
             void caught() { try { flush(); } catch (Exception e) { log(e); } } \
             void cleanup() { try (Lock lock = lock()) { flush(); } finally { unlock(); } } \
             void lambda() { run(() -> { try { flush(); } finally { if (ready()) { unlock(); } } }); } \
             void guarded() { synchronized (this) { flush(); } } \
             void labeled() { done: { flush(); } } \
             void nested() { { { } } } \
             }",
        );
    }

    #[test]
    fn deletes_the_line_of_a_return_alone_on_it() {
        tester().fixes(
            "class A {\r\n  void f() {\r\n    g();\r\n    return ;  \r\n  }\r\n}\r\n",
            "class A {\r\n  void f() {\r\n    g();\r\n  }\r\n}\r\n",
        );
    }

    #[test]
    fn wraps_the_kept_text_where_java_requires_a_statement() {
        tester().fixes(
            "class A { \
             void branch(boolean ready) { if (ready) return; else return /* why */; } \
             void labeled() { done: return; } \
             }",
            "class A { \
             void branch(boolean ready) { if (ready) {} else { /* why */} } \
             void labeled() { done: {} } \
             }",
        );
    }

    #[test]
    fn removes_only_the_returns_that_end_their_body() {
        let source = "class A {
void refresh(int mode, boolean ready, boolean dirty) {
    if (mode == 0) {
        pick(() -> {
            reload();
            return; // Falling through still limits the lambda to void-returning targets.
        });
        flush();
        return; // Falling through skips the other branches and ends the method.
    } else if (dirty) {
        switch (mode) {
            case 1:
                if (ready) {
                    return; // Falling through reaches the break, which ends the method.
                }
                break;
            case 2:
                reload();
                return; // Falling through would reach the next label.
            case 3:
                break;
            default:
                reload();
                return; // Falling through leaves the switch and ends the method.
        }
    } else {
        while (next()) {
            if (ready) {
                return; // Falling through would test the loop's condition again.
            }
        }
        if (!ready) {
            return; // Falling through would reach the declaration.
        }
        int attempts;
    }
}
}
";
        let expected = "class A {
void refresh(int mode, boolean ready, boolean dirty) {
    if (mode == 0) {
        pick(() -> {
            reload();
            // Falling through still limits the lambda to void-returning targets.
        });
        flush();
        // Falling through skips the other branches and ends the method.
    } else if (dirty) {
        switch (mode) {
            case 1:
                if (ready) {
                    // Falling through reaches the break, which ends the method.
                }
                break;
            case 2:
                reload();
                return; // Falling through would reach the next label.
            case 3:
                break;
            default:
                reload();
                // Falling through leaves the switch and ends the method.
        }
    } else {
        while (next()) {
            if (ready) {
                return; // Falling through would test the loop's condition again.
            }
        }
        if (!ready) {
            return; // Falling through would reach the declaration.
        }
        int attempts;
    }
}
}
";
        tester().fixes(source, expected);
    }

    #[test]
    fn removes_a_return_that_reaches_the_end_through_a_break() {
        tester().fixes(
            "class A { \
             void breaks(int mode, boolean ready) { switch (mode) { case 1: if (ready) { flush(); return; } break; default: g(); } } \
             void forever(boolean ready) { while (true) { if (ready) { return; } break; } } \
             void next(boolean ready) { while (next()) { if (ready) { return; } break; } } \
             void outer(int mode, boolean ready) { outer: while (next()) { switch (mode) { case 1: if (ready) { return; } break outer; default: g(); } } } \
             void block(boolean ready) { done: { if (ready) { return; } break done; } } \
             void rule(int mode, boolean ready) { switch (mode) { case 1 -> { if (ready) { return; } break; } default -> g(); } } \
             void cleanup(boolean ready) { while (next()) { try { if (ready) { return; } break; } finally { flush(); } } } \
             void lambda(boolean ready) { run(() -> { while (true) { if (ready) { return; } break; } }); } \
             }",
            "class A { \
             void breaks(int mode, boolean ready) { switch (mode) { case 1: if (ready) { flush(); } break; default: g(); } } \
             void forever(boolean ready) { while (true) { if (ready) { } break; } } \
             void next(boolean ready) { while (next()) { if (ready) { } break; } } \
             void outer(int mode, boolean ready) { outer: while (next()) { switch (mode) { case 1: if (ready) { } break outer; default: g(); } } } \
             void block(boolean ready) { done: { if (ready) { } break done; } } \
             void rule(int mode, boolean ready) { switch (mode) { case 1 -> { if (ready) { } break; } default -> g(); } } \
             void cleanup(boolean ready) { while (next()) { try { if (ready) { } break; } finally { flush(); } } } \
             void lambda(boolean ready) { run(() -> { while (true) { if (ready) { } break; } }); } \
             }",
        );
    }

    #[test]
    fn removes_a_return_whatever_its_finally_block_runs() {
        tester().fixes(
            "class A { \
             void loop() { try { return; } finally { for (;;) { if (next()) { break; } } } } \
             void label() { try { return; } finally { done: { if (next()) { break done; } g(); } } } \
             void thrown() { try { return; } finally { throw new Error(); } } \
             void caught() { try { g(); } catch (Exception e) { return; } finally { while (next()) { h(); } } } \
             void nested() { try { try { return; } finally { g(); } } finally { h(); } } \
             void jump() { outer: while (next()) { inner: { try { return; } finally { if (next()) { continue outer; } } } break; } } \
             void inside() { try { g(); } finally { run(() -> { h(); return; }); } } \
             }",
            "class A { \
             void loop() { try { } finally { for (;;) { if (next()) { break; } } } } \
             void label() { try { } finally { done: { if (next()) { break done; } g(); } } } \
             void thrown() { try { } finally { throw new Error(); } } \
             void caught() { try { g(); } catch (Exception e) { } finally { while (next()) { h(); } } } \
             void nested() { try { try { } finally { g(); } } finally { h(); } } \
             void jump() { outer: while (next()) { inner: { try { } finally { if (next()) { continue outer; } } } break; } } \
             void inside() { try { g(); } finally { run(() -> { h(); }); } } \
             }",
        );
    }

    #[test]
    fn leaves_returns_that_falling_through_would_not_end_with() {
        tester().passes(
            "class A { \
             void guard(boolean ready) { if (!ready) { return; } g(); } \
             void declared(boolean ready) { if (!ready) { return; } int attempts; } \
             void asserted(boolean ready) { if (ready) { return; } assert check(); } \
             void empty(boolean ready) { if (ready) { return; } ; } \
             void emptyThenBreak(boolean ready) { while (next()) { if (ready) { return; } ; break; } } \
             void type(boolean ready) { if (ready) { return; } class B {} } \
             void thrown(boolean ready) { if (ready) { return; } throw new Error(); } \
             void locked(boolean ready) { if (ready) { return; } synchronized (this) {} } \
             void falls(int mode) { switch (mode) { case 1: return; default: g(); } } \
             void reached(int mode) { switch (mode) { case 1: return; case 2: default: g(); } } \
             void labels(int mode) { switch (mode) { case 1: flush(); return; case 2: default: } } \
             void label(int mode) { switch (mode) { case 1: flush(); return; default: } } \
             void loop(boolean ready) { do { return; } while (ready); } \
             void each(int[] values) { for (int value : values) { return; } } \
             void forever() { for (;;) { return; } } \
             void unbraced() { for (;;) return; } \
             void again(boolean ready) { while (next()) { if (ready) { return; } } } \
             void continues(boolean ready) { while (next()) { if (ready) { return; } continue; } } \
             void innerLoop(boolean ready) { while (next()) { while (next()) { if (ready) { return; } break; } } } \
             void innerSwitch(int mode, boolean ready) { switch (mode) { default: switch (mode) { case 1: if (ready) { return; } break; } g(); } } \
             void breakThenLabel(int mode, boolean ready) { switch (mode) { case 1: switch (mode) { case 1: if (ready) { return; } break; } default: } } \
             void breakThenMore(boolean ready) { while (next()) { if (ready) { return; } break; } g(); } \
             void finallyBreaks(int mode) { try { return; } finally { switch (mode) { case 1: break; default: break; } } g(); } \
             void finallyInLoop() { for (;;) { try { return; } finally { g(); } } } \
             void cleanup() { try { g(); } finally { return; } } \
             void deeper() { try { g(); } finally { if (ready()) { return; } } } \
             void inner(boolean ready) { class B { void f() { if (ready) { return; } g(); } } g(); } \
             void lambda(boolean ready) { run(() -> { if (ready) { return; } g(); }); } \
             void abrupt() { run(() -> { try { g(); return; } finally { throw new Error(); } }); } \
             void endless() { run(() -> { try { g(); return; } finally { while (RUNNING) { h(); } } }); } \
             }",
        );
    }

    #[test]
    fn leaves_value_returns_and_bodyless_declarations_alone() {
        tester().passes(
            "abstract class A { \
             abstract void f(); \
             int value() { return 1; } \
             void lambda() { run(() -> { return get(); }); } \
             void expression() { run(() -> g()); } \
             void none() { g(); } \
             }",
        );
    }

    #[test]
    fn leaves_a_no_value_return_in_a_non_void_method_alone() {
        // `int f() { return; }` does not compile; reporting it would claim the
        // fix keeps the program valid, and it would not.
        tester().passes("class A { int f() { return; } }");
    }

    #[test]
    fn keeps_comments_written_inside_the_return() {
        // CRLF throughout: the line comment's own terminator is spliced back
        // from the source, never synthesized.
        let source = concat!(
            "class A {\r\n",
            "  void block() { g(); return /* why */; }\r\n",
            "  void line() { g(); return // why\r\n",
            "  ; }\r\n",
            "}",
        );
        let expected = concat!(
            "class A {\r\n",
            "  void block() { g();  /* why */ }\r\n",
            "  void line() { g();  // why\r\n",
            "   }\r\n",
            "}",
        );

        let report = tester().fixes(source, expected);

        insta::assert_snapshot!(report, @r#"
        2:23: warning[redundant-return]: the trailing return is redundant ("return /* why */;")
        3:22: warning[redundant-return]: the trailing return is redundant ("return // why\r\n  ;")
        "#);
    }

    #[test]
    fn removes_a_return_whose_delimiters_are_unicode_escaped() {
        let expected = "class A { void f() { g(); } }";
        tester().fixes(r"class A { void f() { g(); \u0072eturn; } }", expected);
        tester().fixes(r"class A { void f() { g(); return\u003B } }", expected);
        tester().fixes(
            r"class A { void f() { g(); re\uu0074urn /* why */ \uuu003b } }",
            "class A { void f() { g();  /* why */  } }",
        );
    }

    #[test]
    fn removes_adjacent_trailing_returns_in_separate_bodies() {
        tester().fixes(
            "class A { void f() { return; } void g() { return; } }",
            "class A { void f() { } void g() { } }",
        );
    }

    #[test]
    fn removes_a_trailing_return_without_a_final_newline() {
        tester().fixes("class A { void f() { return; } }", "class A { void f() { } }");
    }
}
