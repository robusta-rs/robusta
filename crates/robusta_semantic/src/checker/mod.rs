// Directory adapted from https://github.com/oxc-project/oxc/tree/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/crates/oxc_semantic/src/checker
use robusta_ast::AstKind;

use crate::SemanticBuilder;

mod java;

/// Perform syntax error checking for the given AST node.
///
/// Must be inlined along with `SemanticBuilder::leave_node` so the compiler can see the
/// concrete `AstKind` variant at each call site and eliminate non-matching arms.
#[expect(clippy::inline_always, reason = "enables compile-time match elimination, see doc comment")]
#[inline(always)]
pub fn check<'a>(kind: AstKind<'a>, ctx: &SemanticBuilder<'a>) {
    match kind {
        AstKind::BreakStatement(stmt) => java::check_break_statement(stmt, ctx),
        AstKind::ContinueStatement(stmt) => java::check_continue_statement(stmt, ctx),
        AstKind::LabeledStatement(stmt) => java::check_labeled_statement(stmt, ctx),
        _ => {}
    }
}
