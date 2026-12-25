use crate::*;

impl<'a> Parser<'a> {
    pub(crate) fn ty(&mut self) -> Result<Type<'a>> {
        let start = self.cur_start();
        let element = if self.kind_after_annotations().is_primitive_type() {
            self.primitive_type()?
        } else {
            Type::from(self.class_type()?)
        };
        // Leave annotations before `...` for the varargs parser.
        let dims = self.array_type_dimensions()?;
        if dims.is_empty() {
            return Ok(element);
        }
        Ok(Type::new_array_type(self.end_span(start), element, dims, self))
    }

    /// Parse a type or `void`.
    pub(crate) fn method_result(&mut self) -> Result<MethodResult<'a>> {
        if let Some(token) = self.eat(TokenKind::Void) {
            return Ok(MethodResult::new_void_type(token.span, self));
        }
        Ok(MethodResult::from(self.ty()?))
    }

    /// Parse the type of a variable, where `var` directly before the variable's name is inferred.
    /// Any other `var` names a class, as it could until Java 10.
    pub(crate) fn variable_type(&mut self) -> Result<VariableType<'a>> {
        if self.kind() == TokenKind::Var && self.nth_kind(1).is_identifier() {
            let span = self.bump().span;
            return Ok(VariableType::new_var_type(span, self));
        }
        Ok(VariableType::from(self.ty()?))
    }

    /// Read `var` as the name of a class where the rest of the declaration rules out inference.
    pub(crate) fn resolve_var(&self, ty: VariableType<'a>, can_infer: bool) -> VariableType<'a> {
        match ty {
            VariableType::Var(var) if !can_infer => {
                let name = IdentifierReference::new(var.span, "var", self);
                VariableType::new_simple_class_type(var.span, [], name, None, self)
            }
            ty => ty,
        }
    }

    pub(crate) fn array_type_dimensions(&mut self) -> Result<Vec<'a, ArrayTypeDimension<'a>>> {
        let mut dimensions = Vec::new_in(self);
        while self.kind_after_annotations() == TokenKind::LBracket {
            let start = self.cur_start();
            let annotations = self.annotations()?;
            self.expect(TokenKind::LBracket, "`[` in the array type suffix")?;
            self.expect(TokenKind::RBracket, "`]` after the array type suffix")?;
            dimensions.push(ArrayTypeDimension::new(self.end_span(start), annotations, self));
        }
        Ok(dimensions)
    }

    pub(crate) fn class_type(&mut self) -> Result<ClassType<'a>> {
        self.class_type_allowing_diamond(false)
    }

    /// Parse a class type, each of whose names allows annotations and type
    /// arguments (JLS §4.3). When allowed, `<>` ends it (JLS §15.9).
    pub(crate) fn class_type_allowing_diamond(
        &mut self,
        allow_diamond: bool,
    ) -> Result<ClassType<'a>> {
        let start = self.cur_start();
        let annotations = self.annotations()?;
        let name = self.identifier_reference("a name")?;
        let args = self.type_arguments(allow_diamond)?;
        let mut diamond = args.as_deref().is_some_and(TypeArguments::is_diamond);
        let mut ty =
            ClassType::new_simple_class_type(self.end_span(start), annotations, name, args, self);
        while !diamond && self.at_class_type_continuation() {
            self.bump();
            let annotations = self.annotations()?;
            let name = self.identifier_name("a name")?;
            let args = self.type_arguments(allow_diamond)?;
            diamond = args.as_deref().is_some_and(TypeArguments::is_diamond);
            ty = ClassType::new_qualified_class_type(
                self.end_span(start),
                ty,
                annotations,
                name,
                args,
                self,
            );
        }
        Ok(ty)
    }

    /// Parse the name of a type, whose first name is looked up.
    pub(crate) fn type_name(&mut self) -> Result<TypeName<'a>> {
        let start = self.cur_start();
        let first = self.identifier_reference("a name")?;
        let mut name = TypeName::Identifier(self.alloc(first));
        while self.kind() == TokenKind::Dot && self.nth_kind(1).is_identifier() {
            self.bump();
            let last = self.identifier_name("a name")?;
            name = TypeName::new_qualified_type_name(self.end_span(start), name, last, self);
        }
        Ok(name)
    }

    pub(crate) fn primitive_type(&mut self) -> Result<Type<'a>> {
        let start = self.cur_start();
        let annotations = self.annotations()?;
        let kind = match self.kind() {
            TokenKind::Boolean => PrimitiveTypeKind::Boolean,
            TokenKind::Byte => PrimitiveTypeKind::Byte,
            TokenKind::Char => PrimitiveTypeKind::Char,
            TokenKind::Short => PrimitiveTypeKind::Short,
            TokenKind::Int => PrimitiveTypeKind::Int,
            TokenKind::Long => PrimitiveTypeKind::Long,
            TokenKind::Float => PrimitiveTypeKind::Float,
            TokenKind::Double => PrimitiveTypeKind::Double,
            _ => return Err(diagnostics::expected_primitive_type(self.cur().span)),
        };
        self.bump();
        Ok(Type::new_primitive_type(self.end_span(start), annotations, kind, self))
    }

    /// Check for `.Identifier` or `.@Annotation` type continuation.
    pub(crate) fn at_class_type_continuation(&self) -> bool {
        self.is_class_type_continuation_at(0)
    }

    /// Check type continuation at token `n`.
    fn is_class_type_continuation_at(&self, n: usize) -> bool {
        self.nth_kind(n) == TokenKind::Dot
            && (self.nth_kind(n + 1).is_identifier()
                || (self.nth_kind(n + 1) == TokenKind::At && self.nth_kind(n + 2).is_identifier()))
    }

    /// Parse optional type arguments (JLS §4.5.1), or `<>` as an empty list
    /// when `allow_diamond` allows it (JLS §15.9).
    pub(crate) fn type_arguments(
        &mut self,
        allow_diamond: bool,
    ) -> Result<Option<Box<'a, TypeArguments<'a>>>> {
        let Some(open) = self.eat(TokenKind::Lt) else { return Ok(None) };
        if self.kind() == TokenKind::Gt && !allow_diamond {
            return Err(diagnostics::empty_type_argument_list(self.cur().span));
        }
        let args = self.delimited_list(
            TokenKind::Gt,
            "`>` to close the type argument list",
            open.span,
            Self::type_argument,
        )?;
        Ok(Some(TypeArguments::boxed(self.end_span(open.span.start), args, self)))
    }

    pub(crate) fn type_parameters(&mut self) -> Result<Option<Box<'a, TypeParameters<'a>>>> {
        let Some(open) = self.eat(TokenKind::Lt) else { return Ok(None) };
        if self.kind() == TokenKind::Gt {
            return Err(diagnostics::empty_type_parameter_list(self.cur().span));
        }
        let params = self.delimited_list(
            TokenKind::Gt,
            "`>` to close the type parameter list",
            open.span,
            Self::type_parameter,
        )?;
        Ok(Some(TypeParameters::boxed(self.end_span(open.span.start), params, self)))
    }

    pub(crate) fn type_parameter(&mut self) -> Result<TypeParameter<'a>> {
        let start = self.cur_start();
        let annotations = self.annotations()?;
        let name = self.binding_identifier("a type parameter name")?;
        let mut bounds = Vec::new_in(self);
        if self.eat(TokenKind::Extends).is_some() {
            bounds.push(Type::from(self.class_type()?));
            while self.eat(TokenKind::Amp).is_some() {
                bounds.push(Type::from(self.class_type()?));
            }
        }
        Ok(TypeParameter::new(self.end_span(start), annotations, name, bounds, self))
    }

    pub(crate) fn type_argument(&mut self) -> Result<TypeArgument<'a>> {
        if self.kind_after_annotations() == TokenKind::Question {
            let start = self.cur_start();
            let annotations = self.annotations()?;
            self.expect(TokenKind::Question, "`?` in a wildcard type argument")?;
            let bound = match self.kind() {
                TokenKind::Extends => Some(self.wildcard_bound(WildcardBoundKind::Extends)?),
                TokenKind::Super => Some(self.wildcard_bound(WildcardBoundKind::Super)?),
                _ => None,
            };
            let span = self.end_span(start);
            return Ok(TypeArgument::new_wildcard_type_argument(span, annotations, bound, self));
        }
        Ok(TypeArgument::from(self.ty()?))
    }

    pub(crate) fn wildcard_bound(&mut self, kind: WildcardBoundKind) -> Result<WildcardBound<'a>> {
        let start = self.cur_start();
        self.bump();
        let ty = self.ty()?;
        Ok(WildcardBound::new(self.end_span(start), kind, ty, self))
    }

    pub(crate) fn type_end_from(&self, mut n: usize) -> Option<usize> {
        // Each name may carry annotations and arguments (JLS §4.3).
        n = self.annotations_end_from(n);
        if self.nth_kind(n).is_primitive_type() {
            n += 1;
        } else {
            loop {
                if !self.nth_kind(n).is_identifier() {
                    return None;
                }
                n += 1;
                if self.nth_kind(n) == TokenKind::Lt {
                    n = self.type_arguments_end_from(n + 1)?;
                }
                if !self.is_class_type_continuation_at(n) {
                    break;
                }
                n = self.annotations_end_from(n + 1);
            }
        }
        Some(self.dimensions_end_from(n))
    }

    /// Skip `[]` dimensions with optional leading annotations.
    pub(crate) fn dimensions_end_from(&self, mut n: usize) -> usize {
        loop {
            let after = self.annotations_end_from(n);
            if self.nth_kind(after) == TokenKind::LBracket
                && self.nth_kind(after + 1) == TokenKind::RBracket
            {
                n = after + 2;
            } else {
                return n;
            }
        }
    }

    pub(crate) fn class_literal_type_end_from(&self, n: usize) -> Option<usize> {
        if self.nth_kind(n) == TokenKind::Void { Some(n + 1) } else { self.type_end_from(n) }
    }

    pub(crate) fn type_arguments_end_from(&self, mut n: usize) -> Option<usize> {
        if self.nth_kind(n) == TokenKind::Gt {
            return None;
        }
        loop {
            n = self.type_argument_end_from(n)?;
            match self.nth_kind(n) {
                TokenKind::Comma => n += 1,
                TokenKind::Gt => return Some(n + 1),
                _ => return None,
            }
        }
    }

    pub(crate) fn type_argument_end_from(&self, n: usize) -> Option<usize> {
        let n = self.annotations_end_from(n);
        if self.nth_kind(n) == TokenKind::Question {
            return match self.nth_kind(n + 1) {
                TokenKind::Extends | TokenKind::Super => self.type_end_from(n + 2),
                _ => Some(n + 1),
            };
        }
        self.type_end_from(n)
    }
}
