use robusta_ast::AstKind;
use robusta_macros::declare_robusta_lint;
use robusta_semantic::{AstNode, SymbolKind};

use crate::{LintContext, Rule};

mod diagnostic;
mod fixers;
mod options;
#[cfg(test)]
mod tests;
mod usage;
mod value;

use diagnostic::unused_local_variable_diagnostic;
use options::UnusedLocalVariableConfig;
use usage::Local;

#[derive(Debug, Default, Clone)]
pub struct UnusedLocalVariable(Box<UnusedLocalVariableConfig>);

declare_robusta_lint!(
    /// Reports never-read locals and removes their declarations and writes.
    ///
    /// A deleted statement that directly follows a documentation comment
    /// leaves `;`, which keeps the comment off the next declaration, where a
    /// `@deprecated` tag would mark it deprecated.
    UnusedLocalVariable,
    correctness,
    safe_fix_or_unsafe_fix,
    config = UnusedLocalVariableConfig,
    version = "0.1.0",
    short_description = "Reports local variables whose value is never read.",
);

impl Rule for UnusedLocalVariable {
    fn from_configuration(value: serde_json::Value) -> Result<Self, serde_json::Error> {
        if value.is_null() {
            return Ok(Self::default());
        }
        Ok(Self(serde_json::from_value(value)?))
    }

    fn to_configuration(&self) -> Option<serde_json::Value> {
        self.0.ignore_pattern.as_ref()?;
        Some(serde_json::to_value(&self.0).expect("rule settings should serialize"))
    }

    fn run(&self, node: &AstNode<'_>, context: &LintContext<'_, '_>) {
        let AstKind::VariableDeclarator(declarator) = node.kind() else {
            return;
        };
        let Some(symbol_id) = declarator.name.symbol_id.get() else {
            return;
        };
        let semantic = context.semantic();
        let scoping = semantic.scoping();
        let (name, kind) = (scoping.symbol_name(symbol_id), scoping.symbol_kind(symbol_id));
        if self.0.ignore_pattern.as_ref().is_some_and(|pattern| pattern.is_match(name))
            || !matches!(kind, SymbolKind::LocalVariable | SymbolKind::PatternVariable)
        {
            return;
        }
        if kind == SymbolKind::PatternVariable {
            let nodes = context.nodes();
            let pattern_id = nodes.parent_id(nodes.parent_id(node.id()));
            if !matches!(nodes.parent_kind(pattern_id), AstKind::InstanceofExpression(_)) {
                return;
            }
        }
        let local = Local { semantic, symbol_id };
        if local.is_read() {
            return;
        }
        let diagnostic = unused_local_variable_diagnostic(name, scoping.symbol_span(symbol_id));
        let fix = local.fix(declarator);
        context.diagnostic_with_fix(diagnostic, |_| fix);
    }
}
