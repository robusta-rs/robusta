// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_semantic/src/dot.rs

use robusta_ast::AstKind;
use robusta_cfg::{
    BasicBlock, ControlFlowGraph, DisplayDot, EdgeType, ErrorEdgeKind, Instruction,
    InstructionKind, LabeledInstruction,
    dot::{Attr, Attrs},
    graph::{
        dot::{Config, Dot},
        visit::EdgeRef,
    },
};
use robusta_syntax::node::NodeId;

use crate::AstNodes;

pub trait DebugDot {
    fn debug_dot(&self, nodes: &AstNodes<'_>) -> String;
}

fn debug_ast_kind(nodes: &AstNodes<'_>, id: Option<NodeId>) -> &'static str {
    id.map_or("None", |id| nodes.kind(id).debug_name())
}

impl DebugDot for ControlFlowGraph {
    fn debug_dot(&self, nodes: &AstNodes<'_>) -> String {
        format!(
            "{:?}",
            Dot::with_attr_getters(
                &self.graph,
                &[Config::EdgeNoLabel, Config::NodeNoLabel],
                &|_graph, edge| {
                    let weight = edge.weight();
                    let mut attrs = Attrs::from_iter([("label", format!("{weight:?}"))]);
                    if matches!(weight, EdgeType::Unreachable)
                        || self.basic_block(edge.source()).is_unreachable()
                    {
                        attrs += ("style", "dotted");
                    }

                    match weight {
                        EdgeType::Error(kind) => {
                            attrs += ("color", Attr::ident("red"));
                            if matches!(kind, ErrorEdgeKind::Implicit) {
                                attrs += ("style", Attr::ident("dashed"));
                            }
                        }
                        EdgeType::Backedge => {
                            attrs += ("color", Attr::ident("grey"));
                        }
                        EdgeType::Jump => {
                            attrs += ("color", Attr::ident("green"));
                        }
                        _ => {}
                    }

                    format!("{attrs:?}")
                },
                &|_graph, (_, &basic_block_index)| {
                    let basic_block_debug_str =
                        self.basic_blocks[basic_block_index].debug_dot(nodes);
                    let trimmed_debug_str = basic_block_debug_str.trim();
                    if trimmed_debug_str.is_empty() {
                        format!("label = \"bb{basic_block_index}\" shape = box")
                    } else {
                        format!(
                            "label = \"bb{basic_block_index}\n{trimmed_debug_str}\" shape = box",
                        )
                    }
                },
            )
        )
    }
}

impl DebugDot for BasicBlock {
    fn debug_dot(&self, nodes: &AstNodes<'_>) -> String {
        self.instructions().iter().fold(String::new(), |mut acc, it| {
            acc.push_str(it.debug_dot(nodes).as_str());
            acc.push('\n');
            acc
        })
    }
}

impl DebugDot for Instruction {
    fn debug_dot(&self, nodes: &AstNodes<'_>) -> String {
        match self.kind {
            InstructionKind::Statement => debug_ast_kind(nodes, self.node_id).to_string(),
            InstructionKind::Condition => {
                format!("Condition({})", debug_ast_kind(nodes, self.node_id))
            }
            InstructionKind::Iteration => {
                format!("Iteration({})", debug_ast_kind(nodes, self.node_id))
            }
            InstructionKind::Break(LabeledInstruction::Labeled)
            | InstructionKind::Continue(LabeledInstruction::Labeled) => {
                match self.node_id.map(|id| nodes.kind(id)) {
                    Some(AstKind::BreakStatement(stmt)) if let Some(label) = &stmt.label => {
                        format!("break <{}>", label.name)
                    }
                    Some(AstKind::ContinueStatement(stmt)) if let Some(label) = &stmt.label => {
                        format!("continue <{}>", label.name)
                    }
                    _ => unreachable!("a labeled jump has a label"),
                }
            }
            _ => self.display_dot(),
        }
    }
}
