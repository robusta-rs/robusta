// Directory adapted from https://github.com/oxc-project/oxc/tree/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_cfg/src
mod block;
mod builder;
pub mod dot;

use std::fmt;

use oxc_index::{IndexVec, define_nonmax_u32_index_type};

pub mod graph {
    pub use petgraph::*;
}

pub use block::*;
pub use builder::{ControlFlowGraphBuilder, CtxFlags};
pub use dot::DisplayDot;

pub type BlockNodeId = petgraph::stable_graph::NodeIndex;

define_nonmax_u32_index_type! {
    pub struct BasicBlockId;
}

impl fmt::Display for BasicBlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

pub type Graph = petgraph::graph::DiGraph<BasicBlockId, EdgeType>;

/// Represents the different types of edges in the control flow graph.
///
/// Edges connect basic blocks and represent the possible paths of execution
/// through a file. Each edge type describes a specific kind of control flow
/// transition between blocks.
#[derive(Debug, Clone)]
pub enum EdgeType {
    /// Represents a conditional branch taken when a condition evaluates to a specific value,
    /// or a jump to the target of a `break`, `continue`, or `yield`.
    ///
    /// # Example
    /// ```java
    /// if (x > 0) {  // Jump edge to the branch when true
    ///     foo();
    /// }
    /// ```
    Jump,

    /// Represents sequential control flow that follows the natural execution order.
    ///
    /// # Example
    /// ```java
    /// while (next()) {}
    /// foo();  // Normal edge from the condition when false
    /// ```
    Normal,

    /// Represents a backward edge that creates a cycle in the control flow graph.
    ///
    /// Backedges point from the end of a loop body back to the loop's condition or update.
    ///
    /// # Example
    /// ```java
    /// while (condition) {  // Backedge from end of body back to condition
    ///     body();
    /// }
    /// ```
    Backedge,

    /// Marks the entry into the body of a method, constructor, or lambda, an initializer block,
    /// or a field's initializer.
    ///
    /// Each of these runs apart from the code around it, so this edge is not a path of
    /// execution.
    ///
    /// # Example
    /// ```java
    /// class Outer {
    ///     void inner() {  // NewFunction edge to inner's blocks
    ///     }
    /// }
    /// ```
    NewFunction,

    /// Represents control flow into a `finally` block.
    ///
    /// Every block of the `try` block and of the `catch` clauses has one, since each can end
    /// with an exception.
    ///
    /// # Example
    /// ```java
    /// try {
    ///     risky();
    /// } finally {  // Finalize edge from the try block
    ///     cleanup();
    /// }
    /// ```
    Finalize,

    /// Represents control flow along an exception path.
    ///
    /// # Example
    /// ```java
    /// try {
    ///     mayThrow();  // Error edge to the catch clauses
    /// } catch (Exception e) {
    ///     handle(e);
    /// }
    /// ```
    Error(ErrorEdgeKind),

    /// Represents a control flow path that can never be taken.
    ///
    /// It leads from a jump to the code written after it.
    ///
    /// # Example
    /// ```java
    /// if (ready) {
    ///     return;
    /// }  // Unreachable edge to the end of the branch
    /// ```
    Unreachable,

    /// Marks the convergence point after a `finally` block completes.
    ///
    /// # Example
    /// ```java
    /// try { a(); } finally { b(); }  // Join edge after finally completes
    /// c();  // Execution continues here
    /// ```
    Join,
}

#[derive(Default, Debug, Clone, Copy)]
pub enum ErrorEdgeKind {
    /// Error kind for edges between a block which can throw, to its respective `catch` clauses.
    Explicit,
    /// Any block that can throw would have an implicit error block connected using this kind.
    #[default]
    Implicit,
}

#[derive(Debug)]
pub struct ControlFlowGraph {
    pub graph: Graph,
    pub basic_blocks: IndexVec<BasicBlockId, BasicBlock>,
}

impl ControlFlowGraph {
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// # Panics
    pub fn basic_block(&self, id: BlockNodeId) -> &BasicBlock {
        let ix = *self.graph.node_weight(id).expect("expected a valid node id in self.graph");
        self.basic_blocks.get(ix).expect("expected a valid node id in self.basic_blocks")
    }
}
