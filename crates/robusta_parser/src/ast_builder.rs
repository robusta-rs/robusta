// Adapted from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/crates/oxc_parser/src/ast_builder.rs

use std::cell::Cell;

use robusta_allocator::{Allocator, GetAllocator};
use robusta_ast::builder::{AstBuild, GetAstBuilder};
use robusta_syntax::node::NodeId;

/// Assign IDs as nodes are constructed, reserving zero for the compilation unit.
///
/// IDs follow construction order, rather than visitor order, and may have gaps
/// from discarded nodes, such as those of an ordinary parse that a compact one replaces.
pub struct ParserAstBuilder<'a> {
    allocator: &'a Allocator,
    next_node_id: Cell<u32>,
}

impl<'a> ParserAstBuilder<'a> {
    pub fn new(allocator: &'a Allocator) -> Self {
        Self { allocator, next_node_id: Cell::new(1) }
    }
}

impl<'a> AstBuild<'a> for ParserAstBuilder<'a> {
    #[inline]
    fn node_id(&self) -> NodeId {
        #[cold]
        #[inline(never)]
        fn too_many_ast_nodes() -> ! {
            panic!("Too many AST nodes");
        }

        let id = self.next_node_id.get();
        if id == u32::MAX {
            too_many_ast_nodes();
        }
        self.next_node_id.set(id + 1);
        // SAFETY: `id != u32::MAX` was checked above.
        unsafe { NodeId::from_raw_unchecked(id) }
    }
}

impl<'a> GetAstBuilder<'a> for ParserAstBuilder<'a> {
    type Builder = Self;

    #[inline]
    fn builder(&self) -> &Self {
        self
    }
}

impl<'a> GetAllocator<'a> for ParserAstBuilder<'a> {
    #[inline]
    fn allocator(&self) -> &'a Allocator {
        self.allocator
    }
}
