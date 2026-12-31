use robusta_ast::{
    AstKind, ClassType, Expression, IdentifierReference, ModifierKind, Type, VariableInitializer,
};
use robusta_syntax::operator::{BinaryOp, UnaryOp};

use crate::{ScopeId, SemanticBuilder, binder::has_modifier};

/// What a simple name in a constant expression refers to.
pub enum NameValue<'a> {
    /// A `final` variable of primitive or `String` type declared at `start`: a
    /// constant variable when its initializer is a constant expression
    /// (JLS 4.12.4).
    Initialized { start: u32, initializer: &'a Expression<'a> },
    /// A variable that is never a constant variable.
    Variable,
    /// A name the file does not settle, which may be a constant variable.
    Unknown,
}

/// Follows simple names to their file-local declarations.
pub trait NameContext<'a> {
    fn name_value(&self, _name: &IdentifierReference<'a>) -> NameValue<'a> {
        NameValue::Unknown
    }
}

/// Resolves no name, leaving each one possibly a constant.
pub struct Unresolved;

impl NameContext<'_> for Unresolved {}

impl<'a> NameContext<'a> for SemanticBuilder<'a> {
    fn name_value(&self, name: &IdentifierReference<'a>) -> NameValue<'a> {
        let reference = self.scoping.get_reference(name.reference_id());
        let scope_id = reference.scope_id();
        let (Some(symbol_id), None) = self.resolve(reference) else {
            return NameValue::Unknown;
        };
        let symbol_scope_id = self.scoping.symbol_scope_id(symbol_id);
        let declaration_id = self.scoping.symbol_declaration(symbol_id);
        // A class between the name and its declaration may inherit a field
        // that shadows the declaration (JLS 6.4.1).
        if self
            .scoping
            .scope_ancestors(scope_id)
            .take_while(|&id| id != symbol_scope_id)
            .any(|id| self.may_inherit_fields(id))
        {
            return NameValue::Unknown;
        }
        let AstKind::VariableDeclarator(declarator) = self.nodes.kind(declaration_id) else {
            return if self.scoping.symbol_kind(symbol_id).is_variable() {
                NameValue::Variable
            } else {
                NameValue::Unknown
            };
        };
        let (modifiers, ty) = match self.nodes.parent_kind(declaration_id) {
            AstKind::FieldDeclaration(field) => (&field.modifiers, Some(&field.ty)),
            // A constant initializer gives `var` a primitive or `String` type.
            AstKind::LocalVariableDeclaration(local) => (&local.modifiers, local.ty.as_type()),
            _ => return NameValue::Variable,
        };
        // Interface fields are implicitly final (JLS 9.3).
        let is_final = has_modifier(modifiers, ModifierKind::Final)
            || matches!(
                self.nodes.kind(self.scoping.get_node_id(symbol_scope_id)),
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

impl SemanticBuilder<'_> {
    /// Whether `scope_id` is the body of a type that may inherit fields
    /// (JLS 8.2, 9.2).
    fn may_inherit_fields(&self, scope_id: ScopeId) -> bool {
        self.scoping.scope_is_type(scope_id)
            && match self.nodes.parent_kind(self.scoping.get_node_id(scope_id)) {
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

/// The value of `expression` where the file shows it to be a `boolean` constant
/// expression (JLS 15.29). `before` is as in [`is_constant`].
pub fn constant_boolean<'a>(
    expression: &Expression<'a>,
    names: &impl NameContext<'a>,
    before: u32,
) -> Option<bool> {
    match expression {
        Expression::BooleanLiteral(literal) => Some(literal.value),
        Expression::Identifier(name) => match names.name_value(name) {
            NameValue::Initialized { start, initializer } if start < before => {
                constant_boolean(initializer, names, start)
            }
            _ => None,
        },
        Expression::Parenthesized(parenthesized) => {
            constant_boolean(&parenthesized.expression, names, before)
        }
        Expression::Unary(unary) if unary.op == UnaryOp::Not => {
            constant_boolean(&unary.operand, names, before).map(|value| !value)
        }
        Expression::Binary(binary) => {
            let lhs = constant_boolean(&binary.lhs, names, before)?;
            let rhs = constant_boolean(&binary.rhs, names, before)?;
            match binary.op {
                BinaryOp::And | BinaryOp::BitAnd => Some(lhs && rhs),
                BinaryOp::Or | BinaryOp::BitOr => Some(lhs || rhs),
                BinaryOp::BitXor | BinaryOp::NotEq => Some(lhs != rhs),
                BinaryOp::Eq => Some(lhs == rhs),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether `expression` holds only what a constant expression may hold, or
/// `None` where a name the file does not settle decides.
///
/// Names are followed only to declarations that start before `before`, which
/// ends a chain of initializers even in code that does not compile.
pub fn is_constant<'a>(
    expression: &Expression<'a>,
    names: &impl NameContext<'a>,
    before: u32,
) -> Option<bool> {
    let all = |operands: &[&Expression<'a>]| {
        let mut constant = Some(true);
        for operand in operands {
            match is_constant(operand, names, before) {
                Some(true) => {}
                Some(false) => return Some(false),
                None => constant = None,
            }
        }
        constant
    };
    match expression {
        Expression::IntLiteral(_)
        | Expression::FloatLiteral(_)
        | Expression::CharLiteral(_)
        | Expression::StringLiteral(_)
        | Expression::BooleanLiteral(_) => Some(true),
        Expression::Identifier(name) => match names.name_value(name) {
            NameValue::Initialized { start, initializer } if start < before => {
                is_constant(initializer, names, start)
            }
            NameValue::Variable => Some(false),
            _ => None,
        },
        // A dotted name stays open.
        it if it.is_dotted_name() => None,
        Expression::Parenthesized(parenthesized) => all(&[&parenthesized.expression]),
        Expression::Cast(cast) => all(&[&cast.operand]),
        Expression::Unary(unary) => all(&[&unary.operand]),
        Expression::Binary(binary) => all(&[&binary.lhs, &binary.rhs]),
        Expression::Conditional(conditional) => {
            all(&[&conditional.condition, &conditional.when_true, &conditional.when_false])
        }
        _ => Some(false),
    }
}
