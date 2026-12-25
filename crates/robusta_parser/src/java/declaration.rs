use super::VariableDeclarationParent;
use crate::*;

impl<'a> Parser<'a> {
    /// Check for a type followed by a variable name, after any modifiers.
    pub(crate) fn at_variable_declaration(&self) -> bool {
        self.declared_variable_name().is_some()
    }

    /// Find the variable name after any modifiers and the type.
    pub(crate) fn declared_variable_name(&self) -> Option<usize> {
        self.variable_type_end_from(self.modifier_list_end_from(0))
            .filter(|&name| self.nth_kind(name).is_binding_identifier())
    }

    /// Parse a local variable declaration. A `for` header's declaration ends
    /// at its last declarator, leaving the separator and the `var` check to
    /// the header (JLS §14.14.1).
    pub(crate) fn local_variable_declaration(
        &mut self,
        parent: VariableDeclarationParent,
    ) -> Result<Box<'a, LocalVariableDeclaration<'a>>> {
        let start = self.cur_start();
        let modifiers = self.modifiers()?;
        let ty = self.variable_type()?;
        let first = self.variable_declarator_id("a variable name")?;
        let declarators = self.declarator_list(first)?;
        if matches!(parent, VariableDeclarationParent::Statement) {
            self.expect(TokenKind::Semicolon, "`;` after the variable declaration")?;
            Self::validate_local_variable_type_inference(&ty, &declarators)?;
        }
        Ok(LocalVariableDeclaration::boxed(self.end_span(start), modifiers, ty, declarators, self))
    }

    /// Build the declaration of the one variable an enhanced `for` header, a
    /// resource, or a type pattern declares (JLS §14.14.2, §14.20.3, §14.30.1).
    pub(crate) fn single_variable_declaration(
        &self,
        start: u32,
        modifiers: Vec<'a, Modifier<'a>>,
        ty: VariableType<'a>,
        declarator: VariableDeclarator<'a>,
    ) -> LocalVariableDeclaration<'a> {
        let declarators = Vec::from_iter_in([declarator], self);
        LocalVariableDeclaration::new(self.end_span(start), modifiers, ty, declarators, self)
    }

    pub(crate) fn validate_local_variable_type_inference(
        ty: &VariableType<'a>,
        declarators: &[VariableDeclarator<'a>],
    ) -> Result<()> {
        if !matches!(ty, VariableType::Var(_)) {
            return Ok(());
        }
        if declarators.len() != 1 {
            return Err(diagnostics::multiple_variables_in_var(ty.span()));
        }
        let declarator = &declarators[0];
        Self::reject_var_dims(ty, &declarator.dims)?;
        let Some(init) = &declarator.init else {
            return Err(diagnostics::missing_initializer_in_var(declarator.name.span));
        };
        if matches!(init, VariableInitializer::Array(_)) {
            return Err(diagnostics::array_initializer_in_var(init.span()));
        }
        Ok(())
    }

    pub(crate) fn field_rest(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier>,
        ty: Type<'a>,
        first: BindingIdentifier<'a>,
    ) -> Result<Box<'a, FieldDeclaration<'a>>> {
        let declarators = self.declarator_list(first)?;
        self.expect(TokenKind::Semicolon, "`;` after the field declaration")?;
        Ok(FieldDeclaration::boxed(self.end_span(start), modifiers, ty, declarators, self))
    }

    fn declarator_list(
        &mut self,
        first: BindingIdentifier<'a>,
    ) -> Result<Vec<'a, VariableDeclarator<'a>>> {
        let mut declarators = Vec::new_in(self);
        declarators.push(self.declarator_rest(first)?);
        while self.eat(TokenKind::Comma).is_some() {
            let name = self.variable_declarator_id("a variable name")?;
            declarators.push(self.declarator_rest(name)?);
        }
        Ok(declarators)
    }

    fn declarator_rest(&mut self, name: BindingIdentifier<'a>) -> Result<VariableDeclarator<'a>> {
        let dims = self.variable_declarator_dims(&name)?;
        let init = if self.eat(TokenKind::Assign).is_some() {
            Some(self.variable_initializer()?)
        } else {
            None
        };
        Ok(VariableDeclarator::new(self.end_span(name.span.start), name, dims, init, self))
    }

    fn variable_initializer(&mut self) -> Result<VariableInitializer<'a>> {
        if self.kind() == TokenKind::LBrace {
            let array = self.array_initializer()?;
            return Ok(VariableInitializer::Array(self.alloc(array)));
        }
        Ok(VariableInitializer::from(self.expression()?))
    }

    /// Parse an array initializer with optional trailing comma (JLS §10.6).
    pub(crate) fn array_initializer(&mut self) -> Result<ArrayInitializer<'a>> {
        let open = self.expect(TokenKind::LBrace, "`{` to open the array initializer")?.span;
        let mut elements = Vec::new_in(self);
        let mut missing_comma = false;
        if self.eat(TokenKind::Comma).is_none() {
            while !matches!(self.kind(), TokenKind::RBrace | TokenKind::Eof) {
                elements.push(self.variable_initializer()?);
                if self.eat(TokenKind::Comma).is_none() {
                    missing_comma = true;
                    break;
                }
            }
        }
        self.expect_list_closing(
            TokenKind::RBrace,
            missing_comma.then_some("`,`"),
            "`}` to close the array initializer",
            open,
        )?;
        Ok(ArrayInitializer::new(self.end_span(open.start), elements, self))
    }

    /// Parse post-name dimensions, rejecting them after `_` (JLS §8.3).
    pub(crate) fn variable_declarator_dims(
        &mut self,
        name: &BindingIdentifier<'a>,
    ) -> Result<Vec<'a, ArrayTypeDimension<'a>>> {
        let dims = self.array_type_dimensions()?;
        if let Some(first) = dims.first().filter(|_| name.name == "_") {
            return Err(diagnostics::dimensions_after_underscore(first.span));
        }
        Ok(dims)
    }

    /// `var` forbids array dimensions (JLS §14.4).
    pub(crate) fn reject_var_dims(
        ty: &VariableType<'a>,
        dims: &[ArrayTypeDimension<'a>],
    ) -> Result<()> {
        match (ty, dims.first()) {
            (VariableType::Var(_), Some(first)) => Err(diagnostics::var_array_element(first.span)),
            _ => Ok(()),
        }
    }
}
