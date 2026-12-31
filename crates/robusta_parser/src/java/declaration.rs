use super::VariableDeclarationParent;
use crate::*;

impl<'a> Parser<'a> {
    /// Check for a type followed by a variable name, after any modifiers.
    pub(crate) fn at_variable_declaration(&self) -> bool {
        self.declared_variable_name().is_some()
    }

    /// Find the variable name after any modifiers and the type.
    pub(crate) fn declared_variable_name(&self) -> Option<usize> {
        self.type_end_from(self.modifier_list_end_from(0))
            .filter(|&name| self.nth_kind(name).is_identifier())
    }

    /// Parse a local variable declaration. A `for` header's declaration ends
    /// at its last declarator, leaving the separator to the header
    /// (JLS §14.14.1).
    pub(crate) fn local_variable_declaration(
        &mut self,
        parent: VariableDeclarationParent,
    ) -> Box<'a, LocalVariableDeclaration<'a>> {
        let start = self.cur_start();
        let modifiers = self.variable_modifiers();
        let ty = self.variable_type();
        let first = self.binding_identifier("a variable name");
        let declarators = self.declarator_list(first);
        if matches!(parent, VariableDeclarationParent::Statement) {
            self.expect(TokenKind::Semicolon);
        }
        let ty = self.local_variable_type(ty, &declarators);
        LocalVariableDeclaration::boxed(self.end_span(start), modifiers, ty, declarators, self)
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
        let declarators = Vec::from_value_in(declarator, self);
        LocalVariableDeclaration::new(self.end_span(start), modifiers, ty, declarators, self)
    }

    /// `var` is inferred from the initializer of a single variable without
    /// dimensions (JLS §14.4).
    fn local_variable_type(
        &mut self,
        ty: VariableType<'a>,
        declarators: &[VariableDeclarator<'a>],
    ) -> VariableType<'a> {
        let init = match declarators {
            [declarator] if declarator.dims.is_empty() => declarator.init.as_ref(),
            _ => None,
        };
        if let (VariableType::Var(_), Some(VariableInitializer::Array(array))) = (&ty, init) {
            return self.fatal_error(diagnostics::array_initializer_in_var(array.span));
        }
        self.resolve_var(ty, init.is_some())
    }

    pub(crate) fn field_rest(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier>,
        ty: Type<'a>,
        first: BindingIdentifier<'a>,
    ) -> Box<'a, FieldDeclaration<'a>> {
        let declarators = self.declarator_list(first);
        self.expect(TokenKind::Semicolon);
        FieldDeclaration::boxed(self.end_span(start), modifiers, ty, declarators, self)
    }

    fn declarator_list(&mut self, first: BindingIdentifier<'a>) -> Vec<'a, VariableDeclarator<'a>> {
        let mut declarators = Vec::new_in(self);
        declarators.push(self.declarator_rest(first));
        while self.eat(TokenKind::Comma).is_some() {
            let name = self.binding_identifier("a variable name");
            declarators.push(self.declarator_rest(name));
        }
        declarators
    }

    fn declarator_rest(&mut self, name: BindingIdentifier<'a>) -> VariableDeclarator<'a> {
        let dims = self.array_type_dimensions();
        let init = if self.eat(TokenKind::Assign).is_some() {
            Some(self.variable_initializer())
        } else {
            None
        };
        VariableDeclarator::new(self.end_span(name.span.start), name, dims, init, self)
    }

    fn variable_initializer(&mut self) -> VariableInitializer<'a> {
        if self.kind() == TokenKind::LBrace {
            let array = self.array_initializer();
            return VariableInitializer::Array(self.alloc(array));
        }
        VariableInitializer::from(self.expression())
    }

    /// Parse an array initializer with optional trailing comma (JLS §10.6).
    pub(crate) fn array_initializer(&mut self) -> ArrayInitializer<'a> {
        let open = self.expect(TokenKind::LBrace).span;
        let only_comma = self.eat(TokenKind::Comma).is_some();
        let mut missing_comma = false;
        let elements = self.collect_list(|parser| {
            if only_comma
                || missing_comma
                || matches!(parser.kind(), TokenKind::RBrace | TokenKind::Eof)
            {
                return None;
            }
            let element = parser.variable_initializer();
            missing_comma = parser.eat(TokenKind::Comma).is_none();
            Some(element)
        });
        self.expect_list_closing(
            TokenKind::RBrace,
            missing_comma.then_some(TokenKind::Comma),
            open,
        );
        ArrayInitializer::new(self.end_span(open.start), elements, self)
    }
}
