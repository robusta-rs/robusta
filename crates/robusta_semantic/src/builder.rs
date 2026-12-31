// Adapted from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/crates/oxc_semantic/src/builder.rs

//! Semantic Builder

use std::{
    cell::{Cell, RefCell},
    cmp::Reverse,
    mem,
};

use robusta_ast::{
    AnnotationInterfaceDeclaration, AnnotationInterfaceElementDeclaration, ArrayAccess,
    AssignmentExpression, AssignmentTarget, AstKind, BindingIdentifier, Callee, CatchParameter,
    ClassDeclaration, CompactConstructorDeclaration, CompilationUnit, CompilationUnitContent,
    EnumConstant, EnumDeclaration, FieldAccess, FormalParameter, IdentifierReference,
    ImportDeclaration, InterfaceDeclaration, MethodDeclaration, RecordComponent, RecordDeclaration,
    SimpleClassType, Statement, TypeDeclarationKind, TypeName, TypeParameter, UpdateExpression,
    VariableDeclarator,
};
use robusta_ast_visit::Visit;
use robusta_diagnostics::RobustaDiagnostic;
use robusta_javadoc::JavadocBuilder;
use robusta_span::{ContentEq, GetSpan, Span};
use robusta_str::Ident;
use robusta_syntax::operator::AssignOp;

use crate::{
    AstNodes, JavadocFinder, NodeId, Reference, ReferenceKind, ScopeId, Scoping, Semantic,
    SymbolId, SymbolKind, binder::Binder, checker, completion::can_complete_normally,
    diagnostics::redeclaration, stats::Stats,
};

/// Builds [`Semantic`] in one traversal of a compilation unit.
pub struct SemanticBuilder<'a> {
    pub(crate) current_node_id: NodeId,
    pub(crate) current_scope_id: ScopeId,
    /// How the context the builder is in uses the next name it visits (JLS
    /// 6.5). The name takes it, leaving `Read`.
    current_reference_kind: ReferenceKind,
    pub(crate) nodes: AstNodes<'a>,
    pub(crate) scoping: Scoping<'a>,
    /// Where each symbol is usable, gathered until symbols are indexed.
    symbol_parts: Vec<(SymbolId, Span)>,
    /// Pattern variables whose last part follows an `if` and holds only if
    /// this unmatched branch cannot complete normally.
    pub(crate) pending_patterns: Vec<(SymbolId, &'a Statement<'a>)>,
    /// Pattern variables, sorted, whose last part may not hold: it waits on an
    /// unmatched branch that declarations outside the file decide, or it
    /// follows a `do` body, where only javac keeps the variable in scope.
    pub(crate) possible_patterns: Vec<SymbolId>,
    /// Pattern variables, each with the name of an earlier one it may not
    /// share its name with.
    pub(crate) pattern_redeclarations: Vec<(SymbolId, Span)>,
    errors: RefCell<Vec<RobustaDiagnostic>>,
    javadoc: JavadocBuilder<'a>,
}

/// Data returned by [`SemanticBuilder::build`].
#[derive(Debug)]
pub struct SemanticBuilderReturn<'a> {
    /// Built semantic model.
    pub semantic: Semantic<'a>,
    /// Diagnostics collected during semantic analysis.
    pub diagnostics: Vec<RobustaDiagnostic>,
}

impl Default for SemanticBuilder<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> SemanticBuilder<'a> {
    pub fn new() -> Self {
        Self {
            current_node_id: NodeId::ROOT,
            current_scope_id: ScopeId::ROOT,
            current_reference_kind: ReferenceKind::Read,
            nodes: AstNodes::default(),
            scoping: Scoping::default(),
            symbol_parts: Vec::new(),
            pending_patterns: Vec::new(),
            possible_patterns: Vec::new(),
            pattern_redeclarations: Vec::new(),
            errors: RefCell::new(Vec::new()),
            javadoc: JavadocBuilder::default(),
        }
    }

    /// Build nodes, scopes, symbols, and references in source order.
    pub fn build(mut self, unit: &'a CompilationUnit<'a>) -> SemanticBuilderReturn<'a> {
        self.javadoc = JavadocBuilder::new(unit.source_text, &unit.comments);

        // Use estimated counts of nodes, scopes, symbols, and references to pre-allocate capacity
        // in `AstNodes` and `Scoping`.
        //
        // This means that as we traverse the AST and fill up these structures with data,
        // they rarely need to grow and reallocate - which is an expensive operation as it
        // involves copying all the memory from the old allocation to the new one.
        let stats = Stats::estimate(unit.source_text.len());
        self.nodes.reserve(stats.nodes);
        self.scoping = Scoping::with_capacity(stats.symbols, stats.references, stats.scopes);
        self.symbol_parts.reserve_exact(stats.symbols);

        self.visit_compilation_unit(unit);

        self.scoping.index_symbols(&self.symbol_parts);
        self.end_pattern_scopes();
        self.check_redeclarations();
        self.resolve_all_references();
        self.scoping.index_references();
        let semantic = Semantic {
            source_text: unit.source_text,
            comments: &unit.comments,
            javadocs: JavadocFinder::new(self.javadoc.build()),
            nodes: self.nodes,
            scoping: self.scoping,
        };
        SemanticBuilderReturn { semantic, diagnostics: self.errors.into_inner() }
    }

    /// Push a compile-time error.
    pub(crate) fn error(&self, error: RobustaDiagnostic) {
        self.errors.borrow_mut().push(error);
    }

    pub(crate) fn parent_kind(&self) -> AstKind<'a> {
        self.nodes.parent_kind(self.current_node_id)
    }

    /// Declare `name` in the current scope, usable throughout it.
    pub(crate) fn declare_symbol(
        &mut self,
        name: &BindingIdentifier<'a>,
        kind: SymbolKind,
    ) -> Option<SymbolId> {
        let window = Span::new(0, self.scoping.scope_span(self.current_scope_id).end);
        self.declare_symbol_within(name, kind, window)
    }

    /// Declare a method `name` in the current scope. Methods of one name share a
    /// symbol, which is private only while all of them are.
    pub(crate) fn declare_method(&mut self, name: &BindingIdentifier<'a>, is_private: bool) {
        let declared = self
            .scoping
            .symbols_for_name(self.current_scope_id, Ident::from(name.name))
            .find(|&id| self.scoping.symbol_kind(id) == SymbolKind::Method);
        if let Some(symbol_id) = declared {
            self.scoping.add_symbol_redeclaration(symbol_id, self.current_node_id, name.span);
            *self.scoping.symbol_is_private_mut(symbol_id) &= is_private;
            name.symbol_id.set(Some(symbol_id));
        } else if let Some(symbol_id) = self.declare_symbol(name, SymbolKind::Method) {
            *self.scoping.symbol_is_private_mut(symbol_id) = is_private;
        }
    }

    /// Declare `name` in the current scope, usable only within `window`.
    pub(crate) fn declare_symbol_within(
        &mut self,
        name: &BindingIdentifier<'a>,
        kind: SymbolKind,
        window: Span,
    ) -> Option<SymbolId> {
        self.declare_symbol_in_parts(name, kind, self.current_scope_id, &[window])
    }

    /// Declare `name` in `scope_id`, usable only within `parts`.
    pub(crate) fn declare_symbol_in_parts(
        &mut self,
        name: &BindingIdentifier<'a>,
        kind: SymbolKind,
        scope_id: ScopeId,
        parts: &[Span],
    ) -> Option<SymbolId> {
        let symbol_id =
            self.create_symbol(Ident::from(name.name), name.span, kind, scope_id, parts);
        name.symbol_id.set(symbol_id);
        symbol_id
    }

    /// Declare a compact constructor's parameter for `component`, which stays
    /// the binding of the record component (JLS 8.10.4.2).
    pub(crate) fn declare_compact_constructor_parameter(
        &mut self,
        component: &BindingIdentifier<'a>,
        window: Span,
    ) {
        self.create_symbol(
            Ident::from(component.name),
            component.span,
            SymbolKind::Parameter,
            self.current_scope_id,
            &[window],
        );
    }

    fn create_symbol(
        &mut self,
        name: Ident<'a>,
        name_span: Span,
        kind: SymbolKind,
        scope_id: ScopeId,
        parts: &[Span],
    ) -> Option<SymbolId> {
        // `_` declares nothing: Java 22 leaves it unnamed, and a file does not say which
        // Java version it is written for.
        if name == "_" {
            return None;
        }
        let symbol_id = self.scoping.create_symbol_with_binding(
            name_span,
            name,
            kind,
            scope_id,
            self.current_node_id,
        );
        self.symbol_parts.extend(parts.iter().map(|&part| (symbol_id, part)));
        Some(symbol_id)
    }

    /// Open a scope owned by the current node.
    fn open_scope(&mut self, scope_id: &Cell<Option<ScopeId>>, span: Span, is_type: bool) {
        self.current_scope_id = self.scoping.add_scope(
            Some(self.current_scope_id),
            self.current_node_id,
            span,
            is_type,
        );
        scope_id.set(Some(self.current_scope_id));
    }

    fn reference_identifier(&mut self, name: &IdentifierReference<'a>) {
        let reference_id = self.scoping.create_reference(Reference::new(
            self.current_node_id,
            self.current_scope_id,
            mem::replace(&mut self.current_reference_kind, ReferenceKind::Read),
            Ident::from(name.name),
            name.span,
        ));
        name.reference_id.set(Some(reference_id));
    }

    /// A name in one unmatched branch can fall in the part after another `if`
    /// only when that `if`'s branch ends first, so deciding in order of branch
    /// end decides that part first.
    fn end_pattern_scopes(&mut self) {
        let mut pending = mem::take(&mut self.pending_patterns);
        pending.sort_unstable_by_key(|(_, unmatched)| unmatched.span().end);
        for (symbol_id, unmatched) in pending {
            match can_complete_normally(unmatched, &*self) {
                Some(true) => {
                    self.scoping.pop_symbol_part(symbol_id);
                    if let Ok(index) = self.possible_patterns.binary_search(&symbol_id) {
                        self.possible_patterns.remove(index);
                    }
                }
                Some(false) => {}
                None => {
                    // `part_at` searches the list while later branches are decided.
                    if let Err(index) = self.possible_patterns.binary_search(&symbol_id) {
                        self.possible_patterns.insert(index, symbol_id);
                    }
                }
            }
        }
    }

    /// The one of `id`'s parts that holds `position`, and whether that part
    /// may not hold.
    fn part_at(&self, id: SymbolId, position: u32) -> Option<(Span, bool)> {
        let part = self.scoping.symbol_part_at(id, position)?;
        let possible = self.possible_patterns.binary_search(&id).is_ok()
            && self.scoping.symbol_parts(id).last() == Some(&part);
        Some((part, possible))
    }

    /// A declaration may not share its name with an earlier one in scope that
    /// [`SymbolKind::conflicts_with`] it, or a class with a class that
    /// encloses it (JLS 6.4, 8.1), and a pattern variable may not share its
    /// name with the earlier one [`Self::pattern_redeclarations`] records for
    /// it. Each declaration reports one error. This runs once pattern scopes
    /// end, which can drop a pattern variable's last part. A part that may not
    /// hold shows no error.
    fn check_redeclarations(&mut self) {
        let mut patterns = mem::take(&mut self.pattern_redeclarations).into_iter().peekable();
        for symbol_id in self.scoping.symbol_ids() {
            let pattern =
                patterns.next_if(|&(id, _)| id == symbol_id).map(|(_, declared)| declared);
            let declared = self
                .declaration_in_scope(symbol_id)
                .map(|declared| self.scoping.symbol_span(declared))
                .or(pattern)
                .or_else(|| self.enclosing_type_name(symbol_id));
            if let Some(declared) = declared {
                self.error(redeclaration(
                    self.scoping.symbol_name(symbol_id),
                    declared,
                    self.scoping.symbol_span(symbol_id),
                ));
            }
        }
    }

    /// The earlier same-name declaration in scope at `symbol`'s declaration
    /// that conflicts with it. A member, top-level class, import, or type
    /// parameter conflicts only within its own class body, compilation unit,
    /// or type parameter list; a local declaration, as far as the nearest
    /// class body.
    fn declaration_in_scope(&self, symbol_id: SymbolId) -> Option<SymbolId> {
        let kind = self.scoping.symbol_kind(symbol_id);
        // A method or an import other than a single-type import conflicts
        // with nothing here.
        if !kind.conflicts_with(kind) {
            return None;
        }
        let position = self.scoping.symbol_span(symbol_id).start;
        let symbol_scope_id = self.scoping.symbol_scope_id(symbol_id);
        // A type parameter list is the only one its scope declares, and a
        // type parameter may shadow an enclosing method's or class's.
        let own_scope_only =
            self.scoping.scope_is_type(symbol_scope_id) || kind == SymbolKind::TypeParameter;
        self.scoping
            .scope_ancestors(symbol_scope_id)
            .take_while(|&scope_id| {
                scope_id == symbol_scope_id
                    || !own_scope_only && !self.scoping.scope_is_type(scope_id)
            })
            // A symbol bound before the others of its name conflicts with none.
            // Only a pattern variable in its annotations can precede it in the
            // source, and that one is out of scope at its name.
            .filter(|&scope_id| {
                scope_id != symbol_scope_id || self.scoping.symbol_name_was_bound(symbol_id)
            })
            .find_map(|scope_id| {
                self.scoping.symbols_for_name(scope_id, self.scoping.symbol_ident(symbol_id)).find(
                    |&id| {
                        self.scoping.symbol_kind(id).conflicts_with(kind)
                            && self.scoping.symbol_span(id).start < position
                            && self.part_at(id, position).is_some_and(|(_, possible)| !possible)
                            && !self.imports_same_type(id, symbol_id)
                    },
                )
            })
    }

    /// Whether `import` is a single-type import of the type `symbol` imports
    /// again or declares as a top-level class of this file (JLS 7.5.1).
    fn imports_same_type(&self, import: SymbolId, symbol: SymbolId) -> bool {
        let declaration = |id| self.nodes.kind(self.scoping.symbol_declaration(id));
        let AstKind::ImportDeclaration(import) = declaration(import) else {
            return false;
        };
        if let AstKind::ImportDeclaration(other) = declaration(symbol) {
            return import.content_eq(other);
        }
        let CompilationUnitContent::Ordinary(unit) = &self.nodes.compilation_unit().content else {
            return false;
        };
        import
            .name
            .qualifier()
            .zip(unit.package.as_ref())
            .is_some_and(|(qualifier, package)| qualifier.content_eq(&package.name))
    }

    /// The name of a class or interface that encloses the class or interface
    /// `symbol` and has its simple name (JLS 8.1, 9.1).
    fn enclosing_type_name(&self, symbol: SymbolId) -> Option<Span> {
        if self.scoping.symbol_kind(symbol) != SymbolKind::Type {
            return None;
        }
        self.nodes
            .ancestor_kinds(self.scoping.symbol_declaration(symbol))
            .filter_map(AstKind::as_type_declaration_kind)
            .map(TypeDeclarationKind::name)
            .find(|name| self.scoping.symbol_name(symbol) == name.name)
            .map(|name| name.span)
    }

    fn resolve_all_references(&mut self) {
        for reference_id in self.scoping.references.indices() {
            let (symbol_id, possible_symbol_id) =
                self.resolve(&self.scoping.references[reference_id]);
            let reference = &mut self.scoping.references[reference_id];
            if let Some(symbol_id) = symbol_id {
                reference.set_symbol_id(symbol_id);
            }
            if let Some(symbol_id) = possible_symbol_id {
                reference.set_possible_symbol_id(symbol_id);
            }
        }
    }

    /// The binding of `reference`'s name, and a pattern variable that takes
    /// its place if a part that may not hold does.
    pub(crate) fn resolve(
        &self,
        reference: &Reference<'a>,
    ) -> (Option<SymbolId>, Option<SymbolId>) {
        match self.lookup(reference, true) {
            Some((possible, true)) => {
                (self.lookup(reference, false).map(|(id, _)| id), Some(possible))
            }
            found => (found.map(|(id, _)| id), None),
        }
    }

    /// The binding of `reference`'s name at its position, looked up from its
    /// scope outward, and whether its part may not hold. Such a part counts
    /// only `with_possible`.
    fn lookup(&self, reference: &Reference<'a>, with_possible: bool) -> Option<(SymbolId, bool)> {
        let position = reference.span().start;
        self.scoping.scope_ancestors(reference.scope_id()).find_map(|scope_id| {
            // The binding whose part starts latest before `position` wins.
            // Ties keep the first.
            self.scoping
                .symbols_for_name(scope_id, reference.ident())
                .map(|id| (id, self.scoping.symbol_kind(id)))
                .filter(|(_, kind)| kind.can_be_referenced_by(reference.kind()))
                .filter_map(|(id, kind)| {
                    let (part, possible) = self.part_at(id, position)?;
                    let rank = (lookup_priority(kind), Reverse(part.start));
                    (with_possible || !possible).then_some((id, possible, rank))
                })
                .min_by_key(|&(.., rank)| rank)
                .map(|(id, possible, _)| (id, possible))
        })
    }
}

/// The rank of `kind` among the symbols of one name in a scope. Lookup takes
/// the lowest.
const fn lookup_priority(kind: SymbolKind) -> u8 {
    if kind.is_variable() {
        0
    } else if kind.is_import() {
        2
    } else {
        1
    }
}

impl<'a> Visit<'a> for SemanticBuilder<'a> {
    /// This function must be inlined for the same reason as `leave_node`, here for the match in
    /// `retrieve_attached_javadoc`.
    #[expect(
        clippy::inline_always,
        reason = "enables compile-time match elimination in retrieve_attached_javadoc"
    )]
    #[inline(always)]
    fn enter_node(&mut self, kind: AstKind<'a>) {
        self.javadoc.retrieve_attached_javadoc(kind);
        self.current_node_id =
            self.nodes.add_node(kind, self.current_scope_id, self.current_node_id);
        kind.set_node_id(self.current_node_id);
    }

    /// Both this function and `checker::check` must be inlined. Each `visit_*` method calls
    /// `leave_node` with a statically known `AstKind`, so inlining allows the compiler to
    /// constant-fold `checker::check`'s match, eliminating all non-matching arms.
    #[expect(
        clippy::inline_always,
        reason = "enables compile-time match elimination in checker::check"
    )]
    #[inline(always)]
    fn leave_node(&mut self, kind: AstKind<'a>) {
        checker::check(kind, self);
        self.current_node_id = self.nodes.parent_id(self.current_node_id);
    }

    fn enter_scope(&mut self, scope_id: &Cell<Option<ScopeId>>) {
        let kind = self.nodes.kind(self.current_node_id);
        self.open_scope(scope_id, kind.span(), is_type_scope(kind));
    }

    fn leave_scope(&mut self) {
        if let Some(parent_id) = self.scoping.scope_parent_id(self.current_scope_id) {
            self.current_scope_id = parent_id;
        }
    }

    fn visit_compilation_unit(&mut self, unit: &'a CompilationUnit<'a>) {
        // The root node is its own parent. The root scope has no parent.
        let kind = AstKind::CompilationUnit(unit);
        kind.set_node_id(NodeId::ROOT);
        self.nodes.add_compilation_unit_node(kind, self.current_scope_id);
        self.current_scope_id =
            self.scoping.add_scope(None, self.current_node_id, unit.span, false);
        unit.scope_id.set(Some(self.current_scope_id));
        self.visit_compilation_unit_content(&unit.content);
    }

    fn visit_import_declaration(&mut self, decl: &'a ImportDeclaration<'a>) {
        let kind = AstKind::ImportDeclaration(decl);
        self.enter_node(kind);
        decl.bind(self);
        self.visit_name(&decl.name);
        if let Some(local) = &decl.local {
            self.visit_binding_identifier(local);
        }
        self.leave_node(kind);
    }

    fn visit_class_declaration(&mut self, decl: &'a ClassDeclaration<'a>) {
        let kind = AstKind::ClassDeclaration(decl);
        self.enter_node(kind);
        TypeDeclarationKind::Class(decl).bind(self);
        self.visit_modifiers(&decl.modifiers);
        self.visit_binding_identifier(&decl.name);
        self.enter_scope(&decl.scope_id);
        if let Some(type_params) = &decl.type_params {
            self.visit_type_parameters(type_params);
        }
        if let Some(superclass) = &decl.superclass {
            self.visit_type(superclass);
        }
        self.visit_types(&decl.interfaces);
        self.visit_type_names(&decl.permits);
        self.visit_class_body(&decl.body);
        self.leave_scope();
        self.leave_node(kind);
    }

    fn visit_interface_declaration(&mut self, decl: &'a InterfaceDeclaration<'a>) {
        let kind = AstKind::InterfaceDeclaration(decl);
        self.enter_node(kind);
        TypeDeclarationKind::Interface(decl).bind(self);
        self.visit_modifiers(&decl.modifiers);
        self.visit_binding_identifier(&decl.name);
        self.enter_scope(&decl.scope_id);
        if let Some(type_params) = &decl.type_params {
            self.visit_type_parameters(type_params);
        }
        self.visit_types(&decl.extends);
        self.visit_type_names(&decl.permits);
        self.visit_interface_body(&decl.body);
        self.leave_scope();
        self.leave_node(kind);
    }

    fn visit_enum_declaration(&mut self, decl: &'a EnumDeclaration<'a>) {
        let kind = AstKind::EnumDeclaration(decl);
        self.enter_node(kind);
        TypeDeclarationKind::Enum(decl).bind(self);
        self.visit_modifiers(&decl.modifiers);
        self.visit_binding_identifier(&decl.name);
        self.visit_types(&decl.interfaces);
        self.visit_enum_body(&decl.body);
        self.leave_node(kind);
    }

    fn visit_enum_constant(&mut self, constant: &'a EnumConstant<'a>) {
        let kind = AstKind::EnumConstant(constant);
        self.enter_node(kind);
        constant.bind(self);
        self.visit_modifiers(&constant.modifiers);
        self.visit_binding_identifier(&constant.name);
        if let Some(args) = &constant.args {
            self.visit_expressions(args);
        }
        if let Some(body) = &constant.body {
            self.visit_class_body(body);
        }
        self.leave_node(kind);
    }

    /// A record's members are also in scope in its header (JLS 6.3), so the header and the body
    /// share the body's scope, with the `implements` clause between them outside it.
    fn visit_record_declaration(&mut self, record: &'a RecordDeclaration<'a>) {
        let kind = AstKind::RecordDeclaration(record);
        self.enter_node(kind);
        TypeDeclarationKind::Record(record).bind(self);
        self.visit_modifiers(&record.modifiers);
        self.visit_binding_identifier(&record.name);
        self.enter_scope(&record.scope_id);
        if let Some(type_params) = &record.type_params {
            self.visit_type_parameters(type_params);
        }

        let body = &record.body;
        self.open_scope(&body.scope_id, body.span, true);
        self.visit_record_header(&record.header);
        self.leave_scope();

        self.visit_types(&record.interfaces);

        let body_kind = AstKind::ClassBody(body);
        self.enter_node(body_kind);
        self.current_scope_id = body.scope_id();
        self.scoping.set_node_id(self.current_scope_id, self.current_node_id);
        self.visit_class_members(&body.members);
        self.leave_scope();
        self.leave_node(body_kind);

        self.leave_scope();
        self.leave_node(kind);
    }

    fn visit_record_component(&mut self, component: &'a RecordComponent<'a>) {
        let kind = AstKind::RecordComponent(component);
        self.enter_node(kind);
        component.bind(self);
        self.visit_modifiers(&component.modifiers);
        self.visit_type(&component.ty);
        self.visit_annotations(&component.varargs_annotations);
        self.visit_binding_identifier(&component.name);
        self.leave_node(kind);
    }

    fn visit_annotation_interface_declaration(
        &mut self,
        decl: &'a AnnotationInterfaceDeclaration<'a>,
    ) {
        let kind = AstKind::AnnotationInterfaceDeclaration(decl);
        self.enter_node(kind);
        TypeDeclarationKind::AnnotationInterface(decl).bind(self);
        self.visit_modifiers(&decl.modifiers);
        self.visit_binding_identifier(&decl.name);
        self.visit_annotation_interface_body(&decl.body);
        self.leave_node(kind);
    }

    fn visit_annotation_interface_element_declaration(
        &mut self,
        decl: &'a AnnotationInterfaceElementDeclaration<'a>,
    ) {
        let kind = AstKind::AnnotationInterfaceElementDeclaration(decl);
        self.enter_node(kind);
        decl.bind(self);
        self.visit_modifiers(&decl.modifiers);
        self.visit_type(&decl.ty);
        self.visit_binding_identifier(&decl.name);
        self.visit_array_type_dimensions(&decl.post_paren_dimensions);
        if let Some(default_value) = &decl.default_value {
            self.visit_element_value(default_value);
        }
        self.leave_node(kind);
    }

    fn visit_method_declaration(&mut self, decl: &'a MethodDeclaration<'a>) {
        let kind = AstKind::MethodDeclaration(decl);
        self.enter_node(kind);
        decl.bind(self);
        self.enter_scope(&decl.scope_id);
        self.visit_modifiers(&decl.modifiers);
        if let Some(type_params) = &decl.type_params {
            self.visit_type_parameters(type_params);
        }
        self.visit_method_result(&decl.return_type);
        self.visit_binding_identifier(&decl.name);
        self.visit_formal_parameters(&decl.params);
        self.visit_array_type_dimensions(&decl.post_paren_dimensions);
        self.visit_types(&decl.throws);
        if let Some(body) = &decl.body {
            self.visit_block(body);
        }
        self.leave_scope();
        self.leave_node(kind);
    }

    fn visit_compact_constructor_declaration(
        &mut self,
        decl: &'a CompactConstructorDeclaration<'a>,
    ) {
        let kind = AstKind::CompactConstructorDeclaration(decl);
        self.enter_node(kind);
        self.enter_scope(&decl.scope_id);
        decl.bind(self);
        self.visit_modifiers(&decl.modifiers);
        self.visit_identifier_name(&decl.name);
        self.visit_block(&decl.body);
        self.leave_scope();
        self.leave_node(kind);
    }

    fn visit_type_parameter(&mut self, param: &'a TypeParameter<'a>) {
        let kind = AstKind::TypeParameter(param);
        self.enter_node(kind);
        param.bind(self);
        self.visit_annotations(&param.annotations);
        self.visit_binding_identifier(&param.name);
        self.visit_types(&param.bounds);
        self.leave_node(kind);
    }

    fn visit_formal_parameter(&mut self, param: &'a FormalParameter<'a>) {
        let kind = AstKind::FormalParameter(param);
        self.enter_node(kind);
        param.bind(self);
        self.visit_modifiers(&param.modifiers);
        if let Some(ty) = &param.ty {
            self.visit_variable_type(ty);
        }
        self.visit_annotations(&param.varargs_annotations);
        self.visit_binding_identifier(&param.name);
        self.visit_array_type_dimensions(&param.dims);
        self.leave_node(kind);
    }

    fn visit_variable_declarator(&mut self, decl: &'a VariableDeclarator<'a>) {
        let kind = AstKind::VariableDeclarator(decl);
        self.enter_node(kind);
        decl.bind(self);
        self.visit_binding_identifier(&decl.name);
        self.visit_array_type_dimensions(&decl.dims);
        if let Some(init) = &decl.init {
            self.visit_variable_initializer(init);
        }
        self.leave_node(kind);
    }

    fn visit_catch_parameter(&mut self, param: &'a CatchParameter<'a>) {
        let kind = AstKind::CatchParameter(param);
        self.enter_node(kind);
        param.bind(self);
        self.visit_modifiers(&param.modifiers);
        self.visit_catch_type(&param.ty);
        self.visit_binding_identifier(&param.name);
        self.leave_node(kind);
    }

    fn visit_field_access(&mut self, access: &'a FieldAccess<'a>) {
        // `a.f = 1` writes the field, so `a` is only read.
        self.current_reference_kind = ReferenceKind::Read;
        robusta_ast_visit::walk::walk_field_access(self, access);
    }

    fn visit_callee(&mut self, callee: &'a Callee<'a>) {
        if matches!(callee, Callee::Identifier(_)) {
            self.current_reference_kind = ReferenceKind::Method;
        }
        robusta_ast_visit::walk::walk_callee(self, callee);
    }

    fn visit_array_access(&mut self, access: &'a ArrayAccess<'a>) {
        // `a[i] = 1` writes the element, so `a` and `i` are only read.
        self.current_reference_kind = ReferenceKind::Read;
        robusta_ast_visit::walk::walk_array_access(self, access);
    }

    fn visit_update_expression(&mut self, update: &'a UpdateExpression<'a>) {
        self.current_reference_kind = ReferenceKind::ReadWrite;
        robusta_ast_visit::walk::walk_update_expression(self, update);
    }

    fn visit_assignment_expression(&mut self, assignment: &'a AssignmentExpression<'a>) {
        // A compound assignment reads its target before writing it (JLS 15.26.2).
        if assignment.op != AssignOp::Assign {
            self.current_reference_kind = ReferenceKind::ReadWrite;
        }
        robusta_ast_visit::walk::walk_assignment_expression(self, assignment);
    }

    /// The target is written, and parentheses around it keep it a variable
    /// (JLS 15.8.5).
    fn visit_assignment_target(&mut self, target: &'a AssignmentTarget<'a>) {
        if self.current_reference_kind != ReferenceKind::ReadWrite {
            self.current_reference_kind = ReferenceKind::Write;
        }
        robusta_ast_visit::walk::walk_assignment_target(self, target);
    }

    fn visit_simple_class_type(&mut self, ty: &'a SimpleClassType<'a>) {
        let kind = AstKind::SimpleClassType(ty);
        self.enter_node(kind);
        self.visit_annotations(&ty.annotations);
        self.current_reference_kind = ReferenceKind::Type;
        self.visit_identifier_reference(&ty.name);
        if let Some(args) = &ty.args {
            self.visit_type_arguments(args);
        }
        self.leave_node(kind);
    }

    fn visit_identifier_reference(&mut self, ident: &'a IdentifierReference<'a>) {
        let kind = AstKind::IdentifierReference(ident);
        self.enter_node(kind);
        self.reference_identifier(ident);
        self.leave_node(kind);
    }

    fn visit_type_name(&mut self, name: &'a TypeName<'a>) {
        self.current_reference_kind = ReferenceKind::Type;
        robusta_ast_visit::walk::walk_type_name(self, name);
    }
}

/// A scope that members bind in, because they are in scope only in the body
/// (JLS 6.3).
pub const fn is_type_scope(kind: AstKind<'_>) -> bool {
    matches!(
        kind,
        AstKind::CompactCompilationUnit(_)
            | AstKind::ClassBody(_)
            | AstKind::InterfaceBody(_)
            | AstKind::EnumBody(_)
            | AstKind::AnnotationInterfaceBody(_)
    )
}
