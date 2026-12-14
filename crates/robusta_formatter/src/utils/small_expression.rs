use robusta_ast::{
    ArrayAccess, AssignmentTarget, ClassType, Expression, FieldAccess, InstanceofRhs, Type,
    TypeName, match_class_type,
};

use crate::print::text_block::is_text_block;

/// Whether `expression` is small: simple names, keywords, and literals with at
/// most two `.` or `::`, one binary operator, and one method call, class
/// instance creation, or array access, whose arguments, two at most, or index
/// are each a simple name, keyword, or literal.
///
/// Unary operators, casts, parentheses, type arguments, and the `[]` of an
/// array type do not count. After `instanceof`, a type counts by its name.
pub fn is_small_expression(expression: &Expression<'_>) -> bool {
    Parts::default().add(expression)
}

/// Whether `expression` is small and holds no text block, whose lines keep
/// it off one line.
pub fn is_small_one_line_expression(expression: &Expression<'_>) -> bool {
    let mut parts = Parts::default();
    parts.add(expression) && !parts.has_text_block
}

/// The parts of an expression counted so far.
#[derive(Default)]
struct Parts {
    separators: u8,
    operators: u8,
    calls: u8,
    has_text_block: bool,
}

impl Parts {
    /// Counts the parts of `expression`, or returns false once it is not small.
    fn add(&mut self, expression: &Expression<'_>) -> bool {
        match expression {
            Expression::This(_) | Expression::Super(_) | Expression::Identifier(_) => true,
            Expression::QualifiedThis(this) => {
                self.separator() && self.add_type_name(&this.qualifier)
            }
            Expression::QualifiedSuper(qualified) => {
                self.separator() && self.add_type_name(&qualified.qualifier)
            }
            Expression::ClassLiteral(literal) => {
                self.separator() && literal.ty.as_type().is_none_or(|ty| self.add_type(ty))
            }
            Expression::FieldAccess(access) => self.add_field_access(access),
            Expression::ArrayAccess(access) => self.add_array_access(access),
            Expression::MethodCall(call) => {
                self.call(&call.args)
                    && call.target().is_none_or(|target| self.separator() && self.add(target))
            }
            Expression::ClassInstanceCreation(creation) => {
                creation.body.is_none()
                    && self.call(&creation.args)
                    && self.add_class_type(&creation.ty)
            }
            Expression::QualifiedClassInstanceCreation(creation) => {
                creation.body.is_none()
                    && self.call(&creation.args)
                    && self.separator()
                    && self.add(&creation.qualifier)
            }
            Expression::ArrayCreation(creation) => {
                creation.init.is_none()
                    && self.add_type(&creation.element)
                    && creation
                        .dims
                        .iter()
                        .filter_map(|dim| dim.length.as_ref())
                        .all(|length| self.add(length))
            }
            Expression::MethodReference(reference) => {
                self.separator()
                    && match reference.target.as_expression() {
                        Some(target) => self.add(target),
                        None => self.add_type(reference.target.to_type()),
                    }
            }
            Expression::Binary(binary) => {
                self.operator() && self.add(&binary.lhs) && self.add(&binary.rhs)
            }
            Expression::Instanceof(instanceof) => {
                self.operator()
                    && self.add(&instanceof.operand)
                    && match &instanceof.rhs {
                        InstanceofRhs::TypePattern(pattern) => {
                            pattern.declaration.ty.as_type().is_none_or(|ty| self.add_type(ty))
                        }
                        InstanceofRhs::RecordPattern(_) => false,
                        rhs => self.add_type(rhs.to_type()),
                    }
            }
            Expression::Update(update) => match &update.target {
                AssignmentTarget::Identifier(_) => true,
                AssignmentTarget::FieldAccess(access) => self.add_field_access(access),
                AssignmentTarget::ArrayAccess(access) => self.add_array_access(access),
                AssignmentTarget::Parenthesized(parenthesized) => {
                    self.add(&parenthesized.expression)
                }
            },
            Expression::Unary(unary) => self.add(&unary.operand),
            Expression::Cast(cast) => self.add(&cast.operand),
            Expression::Parenthesized(parenthesized) => self.add(&parenthesized.expression),
            Expression::Assignment(_)
            | Expression::Conditional(_)
            | Expression::Switch(_)
            | Expression::Lambda(_) => false,
            literal => self.add_literal(literal),
        }
    }

    fn add_field_access(&mut self, access: &FieldAccess<'_>) -> bool {
        self.separator() && self.add(&access.target)
    }

    fn add_array_access(&mut self, access: &ArrayAccess<'_>) -> bool {
        self.call(std::slice::from_ref(&access.index)) && self.add(&access.array)
    }

    fn add_type(&mut self, ty: &Type<'_>) -> bool {
        match ty {
            Type::Primitive(_) => true,
            Type::Array(array) => self.add_type(&array.element),
            it @ match_class_type!(Type) => self.add_class_type(it.to_class_type()),
        }
    }

    fn add_class_type(&mut self, ty: &ClassType<'_>) -> bool {
        ty.self_and_qualifiers().skip(1).all(|_| self.separator())
    }

    fn add_type_name(&mut self, name: &TypeName<'_>) -> bool {
        match name {
            TypeName::Identifier(_) => true,
            TypeName::Qualified(name) => self.separator() && self.add_type_name(&name.qualifier),
        }
    }

    /// Counts a method call, class instance creation, or array access whose
    /// arguments or index are `arguments`.
    fn call(&mut self, arguments: &[Expression<'_>]) -> bool {
        self.calls += 1;
        self.calls == 1
            && arguments.len() <= 2
            && arguments.iter().all(|argument| self.add_simple(argument))
    }

    /// Counts `expression`, an argument or index, which must be a simple
    /// name, keyword, or literal.
    fn add_simple(&mut self, expression: &Expression<'_>) -> bool {
        match expression.without_parentheses() {
            Expression::Unary(unary) => self.add_simple(&unary.operand),
            Expression::Cast(cast) => self.add_simple(&cast.operand),
            Expression::Update(update) => update.target.get_identifier_reference().is_some(),
            Expression::This(_) | Expression::Super(_) | Expression::Identifier(_) => true,
            literal => self.add_literal(literal),
        }
    }

    fn add_literal(&mut self, literal: &Expression<'_>) -> bool {
        self.has_text_block |= is_text_block(literal);
        literal.is_literal()
    }

    fn separator(&mut self) -> bool {
        self.separators += 1;
        self.separators <= 2
    }

    fn operator(&mut self) -> bool {
        self.operators += 1;
        self.operators == 1
    }
}
