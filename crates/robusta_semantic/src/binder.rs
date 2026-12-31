//! Declare symbols for Java declarations.

use robusta_ast::{
    AnnotationInterfaceElementDeclaration, AstKind, BindingIdentifier, CatchParameter,
    CompactConstructorDeclaration, EnumConstant, FormalParameter, ImportDeclaration, ImportKind,
    MethodDeclaration, Modifier, ModifierKind, RecordComponent, TypeDeclarationKind, TypeParameter,
    VariableDeclarator,
};
use robusta_span::{GetSpan, Span};

use crate::{
    NodeId, SemanticBuilder, SymbolKind,
    pattern_scope::{PatternScope, pattern_scope},
};

pub trait Binder<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>);
}

impl<'a> Binder<'a> for ImportDeclaration<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        if let Some(local) = &self.local {
            let kind = match self.kind {
                ImportKind::SingleStatic => SymbolKind::StaticImport,
                _ => SymbolKind::TypeImport,
            };
            builder.declare_symbol(local, kind);
        }
    }
}

impl<'a> Binder<'a> for TypeDeclarationKind<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        if let parent @ (AstKind::Block(_) | AstKind::SwitchCase(_)) = builder.parent_kind() {
            // A local type is in scope from its own declaration to the end
            // of its block or case (JLS 6.3).
            let start = builder.nodes.kind(builder.current_node_id).span().start;
            let window = Span::new(start, parent.span().end);
            builder.declare_symbol_within(self.name(), SymbolKind::Type, window);
        } else if let Some(symbol_id) = builder.declare_symbol(self.name(), SymbolKind::Type)
            && has_modifier(self.modifiers(), ModifierKind::Private)
        {
            *builder.scoping.symbol_is_private_mut(symbol_id) = true;
        }
    }
}

impl<'a> Binder<'a> for MethodDeclaration<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        builder.declare_method(&self.name, has_modifier(&self.modifiers, ModifierKind::Private));
    }
}

impl<'a> Binder<'a> for AnnotationInterfaceElementDeclaration<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        builder.declare_method(&self.name, false);
    }
}

impl<'a> Binder<'a> for CompactConstructorDeclaration<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        let body_id = builder.nodes.parent_id(builder.current_node_id);
        if let AstKind::RecordDeclaration(record) = builder.nodes.parent_kind(body_id) {
            // The component names declare parameters in this constructor (JLS 8.10.4.2).
            for component in &record.header.components {
                builder.declare_compact_constructor_parameter(&component.name, self.body.span);
            }
        }
    }
}

impl<'a> Binder<'a> for TypeParameter<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        builder.declare_symbol(&self.name, SymbolKind::TypeParameter);
    }
}

impl<'a> Binder<'a> for RecordComponent<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        builder.declare_symbol(&self.name, SymbolKind::RecordComponent);
    }
}

impl<'a> Binder<'a> for EnumConstant<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        builder.declare_symbol(&self.name, SymbolKind::EnumConstant);
    }
}

impl<'a> Binder<'a> for VariableDeclarator<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        match builder.parent_kind() {
            AstKind::FieldDeclaration(field) => {
                let symbol_id = builder.declare_symbol(&self.name, SymbolKind::Field);
                if let Some(symbol_id) = symbol_id
                    && has_modifier(&field.modifiers, ModifierKind::Private)
                {
                    *builder.scoping.symbol_is_private_mut(symbol_id) = true;
                }
            }
            AstKind::LocalVariableDeclaration(_) => {
                let declaration_id = builder.nodes.parent_id(builder.current_node_id);
                match builder.nodes.parent_kind(declaration_id) {
                    AstKind::EnhancedForStatement(statement) => {
                        builder.declare_symbol_within(
                            &self.name,
                            SymbolKind::EnhancedForVariable,
                            statement.body.span(),
                        );
                    }
                    AstKind::TryStatement(statement) => {
                        let window = Span::new(self.name.span.start, statement.block.span.end);
                        builder.declare_symbol_within(&self.name, SymbolKind::Resource, window);
                    }
                    AstKind::TypePattern(_) => {
                        let pattern_id = builder.nodes.parent_id(declaration_id);
                        bind_pattern_variable(&self.name, pattern_id, builder);
                    }
                    _ => {
                        let scope_end = builder.scoping.scope_span(builder.current_scope_id).end;
                        let window = Span::new(self.name.span.start, scope_end);
                        builder.declare_symbol_within(
                            &self.name,
                            SymbolKind::LocalVariable,
                            window,
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

impl<'a> Binder<'a> for FormalParameter<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        builder.declare_symbol(&self.name, SymbolKind::Parameter);
    }
}

impl<'a> Binder<'a> for CatchParameter<'a> {
    fn bind(&self, builder: &mut SemanticBuilder<'a>) {
        if let AstKind::CatchClause(clause) = builder.parent_kind() {
            builder.declare_symbol_within(
                &self.name,
                SymbolKind::CatchParameter,
                clause.block.span,
            );
        }
    }
}

/// Declare the variable of the type pattern at `pattern_id`, in scope where the
/// pattern has matched (JLS 6.3).
fn bind_pattern_variable<'a>(
    name: &BindingIdentifier<'a>,
    pattern_id: NodeId,
    builder: &mut SemanticBuilder<'a>,
) {
    let PatternScope { scope_id, parts, unmatched, follows_do_body, redeclares } =
        pattern_scope(&builder.nodes, pattern_id, name.name, builder.current_scope_id);
    let symbol_id =
        builder.declare_symbol_in_parts(name, SymbolKind::PatternVariable, scope_id, &parts);
    let Some(symbol_id) = symbol_id else { return };
    if let Some(unmatched) = unmatched {
        builder.pending_patterns.push((symbol_id, unmatched));
    }
    if follows_do_body {
        builder.possible_patterns.push(symbol_id);
    }
    if let Some(declared) = redeclares {
        builder.pattern_redeclarations.push((symbol_id, declared));
    }
}

pub fn has_modifier(modifiers: &[Modifier<'_>], kind: ModifierKind) -> bool {
    modifiers
        .iter()
        .any(|modifier| matches!(modifier, Modifier::Keyword(keyword) if keyword.kind == kind))
}
