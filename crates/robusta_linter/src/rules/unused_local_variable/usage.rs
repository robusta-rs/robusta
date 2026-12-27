use robusta_ast::{AssignmentTarget, AstKind, Expression, IdentifierReference};
use robusta_semantic::{NodeId, Reference, Semantic, SymbolId};
use robusta_span::GetSpan;
use robusta_syntax::operator::AssignOp;

use super::value::Value;

pub(super) struct Local<'a, 's> {
    pub semantic: &'s Semantic<'a>,
    pub symbol_id: SymbolId,
}

impl Local<'_, '_> {
    /// A name that may refer to another binding counts as a read, since the
    /// fix cannot tell whose write it would delete.
    pub fn is_read(&self) -> bool {
        let scoping = self.semantic.scoping();
        // Only an assignment or an update of the local can discard a read of it.
        let is_mutated = scoping.symbol_is_mutated(self.symbol_id);
        scoping.references_for_symbol(self.symbol_id).any(|reference| {
            reference.possible_symbol_id().is_some()
                || reference.kind().is_read() && (!is_mutated || self.update(reference).is_none())
        })
    }

    pub fn update(&self, reference: &Reference<'_>) -> Option<NodeId> {
        let nodes = self.semantic.nodes();
        for (id, node) in nodes.ancestors_enumerated(reference.node_id()) {
            match node.kind() {
                AstKind::AssignmentExpression(assignment) => {
                    if self.is_target(&assignment.target) {
                        if assignment.target.span().contains_inclusive(reference.span()) {
                            return (assignment.op == AssignOp::Assign || self.is_discarded(id))
                                .then_some(id);
                        }
                        if self.is_discarded(id)
                            && !Value::inspect(nodes, id, assignment.value.span()).effect
                        {
                            return Some(id);
                        }
                    }
                    return None;
                }
                AstKind::UpdateExpression(update) if self.is_target(&update.target) => {
                    return self.is_discarded(id).then_some(id);
                }
                AstKind::LambdaExpression(_)
                | AstKind::MethodDeclaration(_)
                | AstKind::ExpressionStatement(_) => return None,
                _ => {}
            }
        }
        None
    }

    pub fn is_target(&self, target: &AssignmentTarget<'_>) -> bool {
        target.get_identifier_reference().is_some_and(|name| self.is_reference(name))
    }

    fn is_reference(&self, name: &IdentifierReference<'_>) -> bool {
        self.semantic.scoping().reference(name.reference_id()).symbol_id() == Some(self.symbol_id)
    }

    pub fn retained_value<'e, 'ast>(
        &self,
        mut expression: &'e Expression<'ast>,
    ) -> &'e Expression<'ast> {
        while let Expression::Assignment(assignment) = expression {
            if assignment.op != AssignOp::Assign || !self.is_target(&assignment.target) {
                break;
            }
            expression = &assignment.value;
        }
        expression
    }

    pub fn is_discarded(&self, mut id: NodeId) -> bool {
        let nodes = self.semantic.nodes();
        while id != NodeId::ROOT {
            let parent = nodes.parent_id(id);
            match nodes.kind(parent) {
                AstKind::ParenthesizedExpression(_) => id = parent,
                AstKind::ExpressionStatement(_) | AstKind::StatementExpressionList(_) => {
                    return true;
                }
                AstKind::SwitchRule(_) => {
                    return nodes
                        .ancestor_kinds(parent)
                        .find_map(|kind| match kind {
                            AstKind::SwitchStatement(_) => Some(true),
                            AstKind::SwitchExpression(_) => Some(false),
                            _ => None,
                        })
                        .unwrap_or(false);
                }
                _ => return false,
            }
        }
        false
    }

    pub fn declaration_id(&self) -> NodeId {
        self.semantic.scoping().symbol(self.symbol_id).declaration_node_id()
    }
}
