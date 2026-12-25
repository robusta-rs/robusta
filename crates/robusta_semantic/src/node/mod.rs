// Adapted from https://github.com/oxc-project/oxc/blob/7d2275e795c0353e3c5e7084155f17b2e4da067b/crates/oxc_semantic/src/node/mod.rs

mod nodes;

pub use nodes::AstNodes;

use std::{fmt, marker::PhantomData, mem, ptr::NonNull};

use robusta_ast::{AstKind, AstType};
use robusta_syntax::{node::NodeId, scope::ScopeId};

// Mirrors the tag and payload union of `#[repr(C, u8)] AstKind`.
#[repr(C)]
struct AstKindParts {
    ty: AstType,
    ptr: NonNull<()>,
}

/// One concrete syntax node and the scope it sits in.
#[derive(Clone, Copy)]
pub struct AstNode<'a> {
    // Store the parts separately so `scope_id` fits in `AstKind`'s padding on 64-bit targets.
    // Always keep the tag and pointer from the same `AstKind`.
    ptr: NonNull<()>,
    ty: AstType,
    marker: PhantomData<AstKind<'a>>,
    scope_id: ScopeId,
}

const _: () = {
    #[cfg(target_pointer_width = "64")]
    assert!(size_of::<AstNode>() == 16);
    #[cfg(target_pointer_width = "32")]
    assert!(size_of::<AstNode>() == 12);
    assert!(align_of::<AstNode>() == align_of::<AstKind>());
};

impl fmt::Debug for AstNode<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AstNode")
            .field("kind", &self.kind())
            .field("scope_id", &self.scope_id)
            .finish()
    }
}

impl<'a> AstNode<'a> {
    pub(crate) const fn new(kind: AstKind<'a>, scope_id: ScopeId) -> Self {
        // SAFETY: `AstKind` has `AstType`'s `u8` discriminants and every variant
        // contains one thin shared reference, with the layout of `NonNull<()>`.
        let AstKindParts { ty, ptr } = unsafe { mem::transmute::<AstKind<'a>, AstKindParts>(kind) };
        Self { ptr, ty, marker: PhantomData, scope_id }
    }

    #[inline]
    pub const fn kind(&self) -> AstKind<'a> {
        // SAFETY: This reverses the conversion in `new`. The tag and pointer
        // are unchanged and the marker retains the original borrow for `'a`.
        unsafe {
            mem::transmute::<AstKindParts, AstKind<'a>>(AstKindParts { ty: self.ty, ptr: self.ptr })
        }
    }

    /// Node id assigned to this AST node.
    #[inline]
    pub fn id(&self) -> NodeId {
        self.kind().node_id()
    }

    /// The scope this node is in, not the scope it creates.
    #[inline]
    pub const fn scope_id(&self) -> ScopeId {
        self.scope_id
    }
}
