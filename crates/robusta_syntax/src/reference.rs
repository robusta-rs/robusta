// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_syntax/src/reference.rs

use oxc_index::define_nonmax_u32_index_type;
use robusta_ast_macros::ast;
use robusta_span::Span;
use robusta_str::Ident;

use crate::{node::NodeId, scope::ScopeId, symbol::SymbolId};

define_nonmax_u32_index_type! {
    /// Stable index of one resolved name reference in a compilation unit.
    #[ast]
    #[content_eq(skip)]
    pub struct ReferenceId;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceKind {
    Read,
    Write,
    ReadWrite,
    Type,
    Method,
}

impl ReferenceKind {
    #[inline]
    pub const fn is_read(self) -> bool {
        !matches!(self, Self::Write)
    }

    #[inline]
    pub const fn is_write(self) -> bool {
        matches!(self, Self::Write | Self::ReadWrite)
    }
}

/// One simple-name use and its file-local resolution, if any.
#[derive(Debug)]
pub struct Reference<'a> {
    name: Ident<'a>,
    span: Span,
    kind: ReferenceKind,
    scope_id: ScopeId,
    node_id: NodeId,
    symbol_id: Option<SymbolId>,
    possible_symbol_id: Option<SymbolId>,
}

impl<'a> Reference<'a> {
    /// Create a new unresolved reference.
    #[inline]
    pub const fn new(
        node_id: NodeId,
        scope_id: ScopeId,
        kind: ReferenceKind,
        name: Ident<'a>,
        span: Span,
    ) -> Self {
        Self { name, span, kind, scope_id, node_id, symbol_id: None, possible_symbol_id: None }
    }

    #[inline]
    pub fn name(&self) -> &'a str {
        self.name.as_str()
    }

    /// The name with its precomputed hash, to look up a scope's symbols by.
    #[inline]
    pub const fn ident(&self) -> Ident<'a> {
        self.name
    }

    #[inline]
    pub const fn span(&self) -> Span {
        self.span
    }

    #[inline]
    pub const fn kind(&self) -> ReferenceKind {
        self.kind
    }

    #[inline]
    pub const fn scope_id(&self) -> ScopeId {
        self.scope_id
    }

    #[inline]
    pub const fn node_id(&self) -> NodeId {
        self.node_id
    }

    #[inline]
    pub const fn symbol_id(&self) -> Option<SymbolId> {
        self.symbol_id
    }

    #[inline]
    pub const fn set_symbol_id(&mut self, symbol_id: SymbolId) {
        self.symbol_id = Some(symbol_id);
    }

    /// A pattern variable the name refers to instead of
    /// [`symbol_id`](Self::symbol_id) where the pattern's part after a
    /// statement holds. Declarations outside the file decide whether an `if`'s
    /// unmatched branch can complete normally (JLS 6.3.2.2). Only javac keeps
    /// a variable that the body of a `do` introduces (JLS 6.3.2.4), and only
    /// javac 17 one after a labeled `if` that a `break` exits (JLS 6.3.2.7).
    #[inline]
    pub const fn possible_symbol_id(&self) -> Option<SymbolId> {
        self.possible_symbol_id
    }

    #[inline]
    pub const fn set_possible_symbol_id(&mut self, symbol_id: SymbolId) {
        self.possible_symbol_id = Some(symbol_id);
    }
}
