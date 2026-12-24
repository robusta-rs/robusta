// Adapted from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/crates/oxc_semantic/src/builder.rs

//! Semantic Builder

use std::{
    cell::{Cell, OnceCell, RefCell},
    cmp::Reverse,
    mem,
};

use robusta_ast::{
    AnnotationInterfaceDeclaration, AnnotationInterfaceElementDeclaration, ArrayAccess,
    AssignmentExpression, AssignmentTarget, AstKind, BindingIdentifier, Callee, CatchParameter,
    ClassDeclaration, ClassType, CompactConstructorDeclaration, CompilationUnit,
    CompilationUnitContent, EnumConstant, EnumDeclaration, FieldAccess, FormalParameter,
    IdentifierReference, ImportDeclaration, ImportKind, InterfaceDeclaration, MethodDeclaration,
    ModifierKind, RecordComponent, RecordDeclaration, SimpleClassType, Statement, Type,
    TypeDeclarationKind, TypeName, TypeParameter, UpdateExpression, VariableDeclarator,
    VariableInitializer,
};
use robusta_ast_visit::Visit;
use robusta_diagnostics::RobustaDiagnostic;
use robusta_span::{ContentEq, GetSpan, Span};
use robusta_str::Ident;
use robusta_syntax::operator::AssignOp;

use crate::{
    AstNodes, NodeId, Reference, ReferenceKind, ScopeId, Scoping, Semantic, Symbol, SymbolId,
    SymbolKind,
    binder::{Binder, has_modifier},
    checker,
    diagnostics::redeclaration,
    pattern_scope::{NameContext, NameValue, can_complete_normally},
};

/// Builds [`Semantic`] in one traversal of a compilation unit.
#[derive(Debug)]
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
    /// Pattern variables, sorted, whose last part waits on an unmatched
    /// branch that declarations outside the file decide, so it may not hold.
    possible_patterns: Vec<SymbolId>,
    /// Pattern variables, each with the name of an earlier one it may not
    /// share its name with.
    pub(crate) pattern_redeclarations: Vec<(SymbolId, Span)>,
    errors: RefCell<Vec<RobustaDiagnostic>>,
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
        }
    }

    /// Build nodes, scopes, symbols, and references in source order.
    pub fn build(mut self, unit: &'a CompilationUnit<'a>) -> SemanticBuilderReturn<'a> {
        self.visit_compilation_unit(unit);

        self.scoping.index_symbols(&self.symbol_parts);
        self.end_pattern_scopes();
        self.check_redeclarations();
        self.resolve_all_references();
        self.scoping.index_references();
        let semantic = Semantic {
            source_text: unit.source_text,
            comments: &unit.comments,
            javadocs: OnceCell::new(),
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
        let window = Span::new(0, self.scoping.scope(self.current_scope_id).span.end);
        self.declare_symbol_within(name, kind, window)
    }

    /// Declare a method `name` in the current scope. Methods of one name share a
    /// symbol, which is private only while all of them are.
    pub(crate) fn declare_method(&mut self, name: &BindingIdentifier<'a>, is_private: bool) {
        let declared = self
            .scoping
            .symbols_for_name(self.current_scope_id, Ident::from(name.name))
            .find(|(_, symbol)| symbol.kind == SymbolKind::Method)
            .map(|(id, _)| id);
        if let Some(symbol_id) = declared {
            self.scoping.add_symbol_redeclaration(symbol_id, self.current_node_id, name.span);
            self.scoping.symbols[symbol_id].is_private &= is_private;
            name.symbol_id.set(Some(symbol_id));
        } else if let Some(symbol_id) = self.declare_symbol(name, SymbolKind::Method) {
            self.scoping.symbols[symbol_id].is_private = is_private;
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
        // The unnamed `_` declares nothing.
        if name == "_" {
            return None;
        }
        let symbol_id = self.scoping.create_symbol_with_binding(Symbol {
            name,
            name_span,
            kind,
            scope_id,
            declaration_node_id: self.current_node_id,
            is_private: false,
            name_was_bound: false,
        });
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
        let reference_id = self.scoping.create_reference(Reference {
            name: Ident::from(name.name),
            span: name.span,
            kind: mem::replace(&mut self.current_reference_kind, ReferenceKind::Read),
            scope_id: self.current_scope_id,
            node_id: self.current_node_id,
            symbol_id: None,
            possible_symbol_id: None,
        });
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
                Some(true) => self.scoping.pop_symbol_part(symbol_id),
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
        for symbol_id in self.scoping.symbols.indices() {
            let symbol = &self.scoping.symbols[symbol_id];
            let pattern =
                patterns.next_if(|&(id, _)| id == symbol_id).map(|(_, declared)| declared);
            let declared = self
                .declaration_in_scope(symbol)
                .map(|declared| self.scoping.symbols[declared].name_span)
                .or(pattern)
                .or_else(|| self.enclosing_type_name(symbol));
            if let Some(declared) = declared {
                self.error(redeclaration(symbol.name(), declared, symbol.name_span));
            }
        }
    }

    /// The earlier same-name declaration in scope at `symbol`'s declaration
    /// that conflicts with it. A member, top-level class, import, or type
    /// parameter conflicts only within its own class body, compilation unit,
    /// or type parameter list; a local declaration, as far as the nearest
    /// class body.
    fn declaration_in_scope(&self, symbol: &Symbol<'a>) -> Option<SymbolId> {
        // A method or an import other than a single-type import conflicts
        // with nothing here.
        if !symbol.kind.conflicts_with(symbol.kind) {
            return None;
        }
        let position = symbol.name_span.start;
        // A type parameter list is the only one its scope declares, and a
        // type parameter may shadow an enclosing method's or class's.
        let own_scope_only =
            self.scoping.scope(symbol.scope_id).is_type || symbol.kind == SymbolKind::TypeParameter;
        self.scoping
            .scope_ancestors(symbol.scope_id)
            .take_while(|&scope_id| {
                scope_id == symbol.scope_id
                    || !own_scope_only && !self.scoping.scope(scope_id).is_type
            })
            // A symbol bound before the others of its name conflicts with none.
            // Only a pattern variable in its annotations can precede it in the
            // source, and that one is out of scope at its name.
            .filter(|&scope_id| scope_id != symbol.scope_id || symbol.name_was_bound)
            .find_map(|scope_id| {
                self.scoping
                    .symbols_for_name(scope_id, symbol.name)
                    .find(|&(id, candidate)| {
                        candidate.kind.conflicts_with(symbol.kind)
                            && candidate.name_span.start < position
                            && self.part_at(id, position).is_some_and(|(_, possible)| !possible)
                            && !self.imports_same_type(candidate, symbol)
                    })
                    .map(|(id, _)| id)
            })
    }

    /// Whether `import` is a single-type import of the type `symbol` imports
    /// again or declares as a top-level class of this file (JLS 7.5.1).
    fn imports_same_type(&self, import: &Symbol<'a>, symbol: &Symbol<'a>) -> bool {
        let AstKind::ImportDeclaration(import) = self.nodes.kind(import.declaration_node_id) else {
            return false;
        };
        if let AstKind::ImportDeclaration(other) = self.nodes.kind(symbol.declaration_node_id) {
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
    fn enclosing_type_name(&self, symbol: &Symbol<'a>) -> Option<Span> {
        if symbol.kind != SymbolKind::Type {
            return None;
        }
        self.nodes
            .ancestor_kinds(symbol.declaration_node_id)
            .filter_map(AstKind::as_type_declaration_kind)
            .map(TypeDeclarationKind::name)
            .find(|name| symbol.name == name.name)
            .map(|name| name.span)
    }

    fn resolve_all_references(&mut self) {
        for reference_id in self.scoping.references.indices() {
            let (symbol_id, possible_symbol_id) =
                self.resolve(&self.scoping.references[reference_id]);
            let reference = &mut self.scoping.references[reference_id];
            reference.symbol_id = symbol_id;
            reference.possible_symbol_id = possible_symbol_id;
        }
    }

    /// The binding of `reference`'s name, and a pattern variable that takes
    /// its place if a part that may not hold does.
    fn resolve(&self, reference: &Reference<'a>) -> (Option<SymbolId>, Option<SymbolId>) {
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
        let position = reference.span.start;
        self.scoping.scope_ancestors(reference.scope_id).find_map(|scope_id| {
            // The binding whose part starts latest before `position` wins.
            // Ties keep the first.
            self.scoping
                .symbols_for_name(scope_id, reference.name)
                .filter(|(_, symbol)| compatible(symbol.kind, reference.kind))
                .filter_map(|(id, symbol)| {
                    let (part, possible) = self.part_at(id, position)?;
                    let rank = (symbol_priority(symbol.kind), Reverse(part.start));
                    (with_possible || !possible).then_some((id, possible, rank))
                })
                .min_by_key(|&(.., rank)| rank)
                .map(|(id, possible, _)| (id, possible))
        })
    }

    /// Whether `scope_id` is the body of a type that may inherit fields
    /// (JLS 8.2, 9.2).
    fn may_inherit_fields(&self, scope_id: ScopeId) -> bool {
        let scope = self.scoping.scope(scope_id);
        scope.is_type
            && match self.nodes.parent_kind(scope.owner_node_id) {
                AstKind::ClassDeclaration(class) => {
                    class.superclass.is_some() || !class.interfaces.is_empty()
                }
                AstKind::InterfaceDeclaration(interface) => !interface.extends.is_empty(),
                AstKind::EnumDeclaration(declaration) => !declaration.interfaces.is_empty(),
                AstKind::RecordDeclaration(record) => !record.interfaces.is_empty(),
                AstKind::AnnotationInterfaceDeclaration(_) | AstKind::CompilationUnit(_) => false,
                // An anonymous class or an enum constant's body.
                _ => true,
            }
    }
}

impl<'a> NameContext<'a> for SemanticBuilder<'a> {
    fn name_value(&self, name: &IdentifierReference<'a>) -> NameValue<'a> {
        let reference = self.scoping.reference(name.reference_id());
        let scope_id = reference.scope_id;
        let (Some(symbol_id), None) = self.resolve(reference) else {
            return NameValue::Unknown;
        };
        let symbol = &self.scoping.symbols[symbol_id];
        // A class between the name and its declaration may inherit a field
        // that shadows the declaration (JLS 6.4.1).
        if self
            .scoping
            .scope_ancestors(scope_id)
            .take_while(|&id| id != symbol.scope_id)
            .any(|id| self.may_inherit_fields(id))
        {
            return NameValue::Unknown;
        }
        let AstKind::VariableDeclarator(declarator) = self.nodes.kind(symbol.declaration_node_id)
        else {
            return if symbol.kind.is_variable() {
                NameValue::Variable
            } else {
                NameValue::Unknown
            };
        };
        let (modifiers, ty) = match self.nodes.parent_kind(symbol.declaration_node_id) {
            AstKind::FieldDeclaration(field) => (&field.modifiers, Some(&field.ty)),
            // A constant initializer gives `var` a primitive or `String` type.
            AstKind::LocalVariableDeclaration(local) => (&local.modifiers, local.ty.as_type()),
            _ => return NameValue::Variable,
        };
        // Interface fields are implicitly final (JLS 9.3).
        let is_final = has_modifier(modifiers, ModifierKind::Final)
            || matches!(
                self.nodes.kind(self.scoping.scope(symbol.scope_id).owner_node_id),
                AstKind::InterfaceBody(_) | AstKind::AnnotationInterfaceBody(_)
            );
        match declarator.init.as_ref().and_then(VariableInitializer::as_expression) {
            Some(initializer)
                if is_final
                    && declarator.dims.is_empty()
                    && ty.is_none_or(is_primitive_or_string) =>
            {
                NameValue::Initialized { start: declarator.span.start, initializer }
            }
            _ => NameValue::Variable,
        }
    }
}

impl<'a> Visit<'a> for SemanticBuilder<'a> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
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
        if let Some(parent_id) = self.scoping.scope(self.current_scope_id).parent_id {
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
        self.scoping.scopes[self.current_scope_id].owner_node_id = self.current_node_id;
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

/// The types a constant variable can have (JLS 4.12.4).
fn is_primitive_or_string(ty: &Type<'_>) -> bool {
    if matches!(ty, Type::Primitive(_)) {
        return true;
    }
    ty.as_class_type().is_some_and(|ty| {
        ty.name() == "String"
            && (ty.qualifier().is_none()
                || ty.self_and_qualifiers().map(ClassType::name).eq(["String", "lang", "java"]))
    })
}

const fn compatible(symbol: SymbolKind, reference: ReferenceKind) -> bool {
    match reference {
        ReferenceKind::Type => matches!(
            symbol,
            SymbolKind::Type
                | SymbolKind::TypeParameter
                | SymbolKind::Import(ImportKind::SingleType | ImportKind::SingleStatic)
        ),
        ReferenceKind::Method => {
            matches!(symbol, SymbolKind::Method | SymbolKind::Import(ImportKind::SingleStatic))
        }
        ReferenceKind::Read | ReferenceKind::Write | ReferenceKind::ReadWrite => {
            symbol.is_variable()
                || matches!(
                    symbol,
                    SymbolKind::Type
                        | SymbolKind::TypeParameter
                        | SymbolKind::Import(ImportKind::SingleType | ImportKind::SingleStatic)
                )
        }
    }
}

const fn symbol_priority(symbol: SymbolKind) -> u8 {
    match symbol {
        kind if kind.is_variable() => 0,
        SymbolKind::Method | SymbolKind::Type | SymbolKind::TypeParameter => 1,
        SymbolKind::Import(_) => 2,
        _ => 3,
    }
}
