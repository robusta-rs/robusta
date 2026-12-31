// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_semantic/src/scoping.rs

use std::{fmt, marker::PhantomData};

use oxc_index::IndexVec;
use robusta_allocator::{Allocator, HashMap as ArenaHashMap, Vec as ArenaVec, hash_map::Entry};
use robusta_span::Span;
use robusta_str::{ArenaIdentHashMap, Ident};
use robusta_syntax::{
    reference::{Reference, ReferenceId},
    scope::ScopeId,
    symbol::{SymbolId, SymbolKind},
};
use self_cell::self_cell;

use crate::{NodeId, multi_index_vec::multi_index_vec};

/// Same-name symbols in one scope, in declaration order.
/// Java's type, method, and variable namespaces (JLS §6.5) and positional
/// visibility parts require a candidate list.
type ScopeBindings<'cell> = ArenaIdentHashMap<'cell, ArenaVec<'cell, SymbolId>>;

multi_index_vec! {
    /// Scope tree stored as struct-of-arrays in a single allocation.
    ///
    /// Using a single allocation with one `len`/`cap` instead of 4 separate `IndexVec`s
    /// saves memory (no redundant len/cap) and CPU (one bounds check, one capacity
    /// check on push).
    struct ScopeTable<ScopeId> {
        parent_ids => parent_ids_mut: Option<ScopeId>,
        node_ids => node_ids_mut: NodeId,
        spans => spans_mut: Span,
        is_type => is_type_mut: bool,
    }
}

multi_index_vec! {
    /// Symbol table stored as struct-of-arrays in a single allocation.
    ///
    /// The methods of one name in a class share a symbol, since only argument types
    /// choose between them. The symbol's span and declaration are the first method's,
    /// and [`Scoping::symbol_declarations`] gives them all.
    struct SymbolTable<SymbolId> {
        symbol_spans => symbol_spans_mut: Span,
        symbol_kinds => symbol_kinds_mut: SymbolKind,
        symbol_scope_ids => symbol_scope_ids_mut: ScopeId,
        symbol_declarations => symbol_declarations_mut: NodeId,
        is_private => is_private_mut: bool,
        name_was_bound => name_was_bound_mut: bool,
    }
}

self_cell!(
    pub(crate) struct ScopingCell<'a> {
        // The dependent borrows names from the AST as well as arena storage.
        owner: (Allocator, PhantomData<&'a str>),
        #[covariant]
        dependent: ScopingInner,
    }
);

impl fmt::Debug for ScopingCell<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.borrow_dependent().fmt(f)
    }
}

#[derive(Debug)]
pub struct ScopingInner<'cell> {
    symbol_names: ArenaVec<'cell, Ident<'cell>>,
    symbol_parts: ArenaVec<'cell, ArenaVec<'cell, Span>>,
    resolved_references: ArenaVec<'cell, ArenaVec<'cell, ReferenceId>>,
    pub(crate) bindings: IndexVec<ScopeId, ScopeBindings<'cell>>,
    /// Redeclarations of a symbol.
    ///
    /// Once a symbol is redeclared, there are at least two entries here. The first
    /// entry is the original declaration, and the rest are redeclarations.
    symbol_redeclarations: ArenaHashMap<'cell, SymbolId, ArenaVec<'cell, Redeclaration>>,
}

// These relationship families have complete flat owners before indexing.
// Size each list exactly so arena growth does not retain abandoned buffers.
fn relationship_lists<'cell, T: Copy + 'cell>(
    allocator: &'cell Allocator,
    owners: usize,
    relations: impl Iterator<Item = (usize, T)> + Clone,
) -> ArenaVec<'cell, ArenaVec<'cell, T>> {
    let mut counts = vec![0; owners];
    for (owner, _) in relations.clone() {
        counts[owner] += 1;
    }
    let mut lists = ArenaVec::from_iter_in(
        counts.into_iter().map(|count| ArenaVec::with_capacity_in(count, &allocator)),
        &allocator,
    );
    for (owner, id) in relations {
        lists[owner].push(id);
    }
    lists
}

impl<'cell> ScopingInner<'cell> {
    fn new(allocator: &'cell Allocator) -> Self {
        Self {
            symbol_names: ArenaVec::new_in(&allocator),
            symbol_parts: ArenaVec::new_in(&allocator),
            resolved_references: ArenaVec::new_in(&allocator),
            bindings: IndexVec::new(),
            symbol_redeclarations: ArenaHashMap::new_in(allocator),
        }
    }

    fn index_symbols(
        &mut self,
        allocator: &'cell Allocator,
        symbols: usize,
        parts: &[(SymbolId, Span)],
    ) {
        self.symbol_parts = relationship_lists(
            allocator,
            symbols,
            parts.iter().map(|&(symbol_id, part)| (symbol_id.index(), part)),
        );
    }

    fn index_references(
        &mut self,
        allocator: &'cell Allocator,
        symbols: usize,
        references: &IndexVec<ReferenceId, Reference<'cell>>,
    ) {
        self.resolved_references = relationship_lists(
            allocator,
            symbols,
            references.iter_enumerated().flat_map(|(id, reference)| {
                [reference.symbol_id(), reference.possible_symbol_id()]
                    .into_iter()
                    .flatten()
                    .map(move |symbol| (symbol.index(), id))
            }),
        );
    }
}

/// One of the declarations a symbol shares.
#[derive(Debug, Clone, Copy)]
pub struct Redeclaration {
    pub span: Span,
    pub declaration: NodeId,
}

/// Scope tree, symbol table, and resolved references for one compilation unit.
///
/// Alongside the tables, `bindings` maps a scope's simple names to their declared
/// symbols, so neither name resolution nor a lint rule scans the symbol table.
#[derive(Debug)]
pub struct Scoping<'a> {
    scope_table: ScopeTable,
    symbol_table: SymbolTable,
    pub(crate) references: IndexVec<ReferenceId, Reference<'a>>,
    pub(crate) cell: ScopingCell<'a>,
}

impl Default for Scoping<'_> {
    fn default() -> Self {
        Self {
            scope_table: ScopeTable::new(),
            symbol_table: SymbolTable::new(),
            references: IndexVec::new(),
            cell: ScopingCell::new((Allocator::new(), PhantomData), |(allocator, _)| {
                ScopingInner::new(allocator)
            }),
        }
    }
}

impl<'a> Scoping<'a> {
    /// Create an empty [`Scoping`] with capacity for the given number of symbols, references and scopes.
    pub(crate) fn with_capacity(symbols: usize, references: usize, scopes: usize) -> Self {
        let mut scoping = Self::default();
        scoping.symbol_table.reserve(symbols);
        scoping.cell.with_dependent_mut(|_, inner| inner.symbol_names.reserve_exact(symbols));
        scoping.references.reserve(references);
        scoping.scope_table.reserve(scopes);
        scoping.cell.with_dependent_mut(|_, inner| inner.bindings.reserve(scopes));
        scoping
    }

    /// Returns the number of symbols in this table.
    #[inline]
    pub fn symbols_len(&self) -> usize {
        self.symbol_table.len()
    }

    /// Iterate over all symbol IDs in this table.
    pub fn symbol_ids(&self) -> impl ExactSizeIterator<Item = SymbolId> + '_ {
        self.symbol_table.iter_ids()
    }

    /// Get the [`Span`] of the name a symbol is declared with.
    #[inline]
    pub fn symbol_span(&self, symbol_id: SymbolId) -> Span {
        *self.symbol_table.symbol_spans(symbol_id)
    }

    /// Get the identifier name a symbol is bound to.
    #[inline]
    pub fn symbol_name(&self, symbol_id: SymbolId) -> &str {
        self.cell.borrow_dependent().symbol_names[symbol_id.index()].as_str()
    }

    /// Get the [`Ident`] for the identifier name a symbol is bound to.
    #[inline]
    pub fn symbol_ident(&self, symbol_id: SymbolId) -> Ident<'_> {
        self.cell.borrow_dependent().symbol_names[symbol_id.index()]
    }

    #[inline]
    pub fn symbol_kind(&self, symbol_id: SymbolId) -> SymbolKind {
        *self.symbol_table.symbol_kinds(symbol_id)
    }

    /// Get the scope that owns `symbol_id`.
    #[inline]
    pub fn symbol_scope_id(&self, symbol_id: SymbolId) -> ScopeId {
        *self.symbol_table.symbol_scope_ids(symbol_id)
    }

    /// Get the ID of the AST node declaring a symbol.
    #[inline]
    pub fn symbol_declaration(&self, symbol_id: SymbolId) -> NodeId {
        *self.symbol_table.symbol_declarations(symbol_id)
    }

    /// Whether every declaration of the symbol is private.
    #[inline]
    pub fn symbol_is_private(&self, symbol_id: SymbolId) -> bool {
        *self.symbol_table.is_private(symbol_id)
    }

    #[inline]
    pub(crate) fn symbol_is_private_mut(&mut self, symbol_id: SymbolId) -> &mut bool {
        self.symbol_table.is_private_mut(symbol_id)
    }

    /// Whether its scope already bound this name when the symbol was declared.
    #[inline]
    pub(crate) fn symbol_name_was_bound(&self, symbol_id: SymbolId) -> bool {
        *self.symbol_table.name_was_bound(symbol_id)
    }

    /// Returns the number of scopes found in the program. Includes the root scope.
    #[inline]
    pub fn scopes_len(&self) -> usize {
        self.scope_table.len()
    }

    /// Get the parent scope ID, if any.
    #[inline]
    pub fn scope_parent_id(&self, scope_id: ScopeId) -> Option<ScopeId> {
        *self.scope_table.parent_ids(scope_id)
    }

    /// Get the ID of the [`AstNode`](crate::AstNode) that created a scope.
    #[inline]
    pub fn get_node_id(&self, scope_id: ScopeId) -> NodeId {
        *self.scope_table.node_ids(scope_id)
    }

    #[inline]
    pub(crate) fn set_node_id(&mut self, scope_id: ScopeId, node_id: NodeId) {
        *self.scope_table.node_ids_mut(scope_id) = node_id;
    }

    /// Get the span of the node that created a scope, which can hold fields outside the scope.
    #[inline]
    pub(crate) fn scope_span(&self, scope_id: ScopeId) -> Span {
        *self.scope_table.spans(scope_id)
    }

    /// Whether the scope is the body of a type.
    #[inline]
    pub fn scope_is_type(&self, scope_id: ScopeId) -> bool {
        *self.scope_table.is_type(scope_id)
    }

    pub fn references(&self) -> &[Reference<'a>] {
        self.references.as_raw_slice()
    }

    /// Get a resolved or unresolved reference.
    #[inline]
    pub fn get_reference(&self, reference_id: ReferenceId) -> &Reference<'a> {
        &self.references[reference_id]
    }

    /// The parts of its scope where a symbol's simple name refers to it, in source order.
    pub fn symbol_parts(&self, id: SymbolId) -> &[Span] {
        &self.cell.borrow_dependent().symbol_parts[id.index()]
    }

    /// The one of `id`'s [parts](Self::symbol_parts) that holds `position`.
    pub(crate) fn symbol_part_at(&self, id: SymbolId, position: u32) -> Option<Span> {
        self.symbol_parts(id)
            .iter()
            .copied()
            .find(|part| part.start <= position && position <= part.end)
    }

    /// References resolved to a symbol, or that may refer to it as their
    /// [possible symbol](Reference::possible_symbol_id), in source order.
    #[inline]
    pub fn get_resolved_reference_ids(&self, symbol_id: SymbolId) -> &[ReferenceId] {
        &self.cell.borrow_dependent().resolved_references[symbol_id.index()]
    }

    /// Get all redeclarations associated with a symbol.
    pub fn symbol_redeclarations(&self, id: SymbolId) -> &[Redeclaration] {
        self.cell
            .borrow_dependent()
            .symbol_redeclarations
            .get(&id)
            .map_or(&[], |redeclarations| &redeclarations[..])
    }

    /// Get all declaration node IDs for a symbol, in source order.
    pub fn symbol_declarations(&self, id: SymbolId) -> impl Iterator<Item = NodeId> + '_ {
        let redeclarations = self.symbol_redeclarations(id);
        std::iter::once(self.symbol_declaration(id))
            .filter(move |_| redeclarations.is_empty())
            .chain(redeclarations.iter().map(|redeclaration| redeclaration.declaration))
    }

    /// Same-name symbols in a scope, in source order.
    #[inline]
    pub fn symbols_for_name<'s>(
        &'s self,
        scope_id: ScopeId,
        name: Ident<'s>,
    ) -> impl Iterator<Item = SymbolId> + Clone + 's {
        self.cell.borrow_dependent().bindings[scope_id]
            .get(&name)
            .map_or(&[][..], |candidates| &candidates[..])
            .iter()
            .copied()
    }

    /// The references resolved to `symbol_id`, or that may refer to it as their
    /// [possible symbol](Reference::possible_symbol_id), in source order.
    pub fn get_resolved_references(
        &self,
        symbol_id: SymbolId,
    ) -> impl DoubleEndedIterator<Item = &Reference<'a>> + '_ {
        self.get_resolved_reference_ids(symbol_id)
            .iter()
            .map(|&reference_id| self.get_reference(reference_id))
    }

    /// Whether an assignment or an update targets the symbol.
    pub fn symbol_is_mutated(&self, symbol_id: SymbolId) -> bool {
        self.get_resolved_references(symbol_id).any(|reference| reference.kind().is_write())
    }

    /// Get whether a symbol is unused (i.e. not read or written after declaration).
    pub fn symbol_is_unused(&self, symbol_id: SymbolId) -> bool {
        self.get_resolved_reference_ids(symbol_id).is_empty()
    }

    /// The scope and its ancestors, innermost first.
    pub fn scope_ancestors(&self, scope_id: ScopeId) -> impl Iterator<Item = ScopeId> + '_ {
        std::iter::successors(Some(scope_id), |&id| self.scope_parent_id(id))
    }

    pub(crate) fn add_scope(
        &mut self,
        parent_id: Option<ScopeId>,
        node_id: NodeId,
        span: Span,
        is_type: bool,
    ) -> ScopeId {
        let scope_id = self.scope_table.push(parent_id, node_id, span, is_type);
        self.cell.with_dependent_mut(|(allocator, _), inner| {
            inner.bindings.push(ArenaHashMap::new_in(allocator));
        });
        scope_id
    }

    /// Create a new symbol, append symbol metadata to the symbol table, and bind it to a scope.
    pub(crate) fn create_symbol_with_binding(
        &mut self,
        span: Span,
        name: Ident<'a>,
        kind: SymbolKind,
        scope_id: ScopeId,
        node_id: NodeId,
    ) -> SymbolId {
        self.cell.with_dependent_mut(|(allocator, _), inner| {
            let symbols = inner.bindings[scope_id]
                .entry(name)
                .or_insert_with(|| ArenaVec::with_capacity_in(1, &allocator));
            let name_was_bound = !symbols.is_empty();
            let symbol_id =
                self.symbol_table.push(span, kind, scope_id, node_id, false, name_was_bound);
            inner.symbol_names.push(name);
            symbols.push(symbol_id);
            symbol_id
        })
    }

    /// Record a redeclaration for an existing symbol.
    pub(crate) fn add_symbol_redeclaration(
        &mut self,
        symbol_id: SymbolId,
        declaration: NodeId,
        span: Span,
    ) {
        let first = Redeclaration {
            span: self.symbol_span(symbol_id),
            declaration: self.symbol_declaration(symbol_id),
        };
        self.cell.with_dependent_mut(|(allocator, _), inner| {
            let redeclaration = Redeclaration { span, declaration };
            match inner.symbol_redeclarations.entry(symbol_id) {
                Entry::Occupied(occupied) => occupied.into_mut().push(redeclaration),
                Entry::Vacant(vacant) => {
                    vacant.insert(ArenaVec::from_array_in([first, redeclaration], &allocator));
                }
            }
        });
    }

    pub(crate) fn create_reference(&mut self, reference: Reference<'a>) -> ReferenceId {
        self.references.push(reference)
    }

    pub(crate) fn index_symbols(&mut self, parts: &[(SymbolId, Span)]) {
        self.cell.with_dependent_mut(|(allocator, _), inner| {
            inner.index_symbols(allocator, self.symbol_table.len(), parts);
        });
    }

    pub(crate) fn pop_symbol_part(&mut self, id: SymbolId) {
        self.cell.with_dependent_mut(|_, inner| {
            inner.symbol_parts[id.index()].pop();
        });
    }

    pub(crate) fn index_references(&mut self) {
        self.cell.with_dependent_mut(|(allocator, _), inner| {
            inner.index_references(allocator, self.symbol_table.len(), &self.references);
        });
    }
}
