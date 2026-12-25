use crate::*;

impl<'a> Parser<'a> {
    pub(crate) fn method_rest(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier>,
        type_params: Option<Box<'a, TypeParameters<'a>>>,
        return_type: MethodResult<'a>,
        name: BindingIdentifier<'a>,
    ) -> Result<Box<'a, MethodDeclaration<'a>>> {
        let params = self.formal_parameters()?;
        // Leave `[` after `void` for the body diagnostic.
        let post_paren_dimensions = if matches!(return_type, MethodResult::Void(_)) {
            Vec::new_in(self)
        } else {
            self.array_type_dimensions()?
        };
        let throws = self.throws_clause()?;
        let body = if self.kind() == TokenKind::LBrace {
            Some(self.block()?)
        } else {
            self.expect(TokenKind::Semicolon, "a method body or `;`")?;
            None
        };
        Ok(MethodDeclaration::boxed(
            self.end_span(start),
            modifiers,
            type_params,
            return_type,
            name,
            params,
            post_paren_dimensions,
            throws,
            body,
            self,
        ))
    }

    pub(crate) fn constructor_rest(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier>,
        type_params: Option<Box<'a, TypeParameters<'a>>>,
    ) -> Result<Box<'a, ConstructorDeclaration<'a>>> {
        let name = self.identifier_name("a constructor name")?;
        let params = self.formal_parameters()?;
        let throws = self.throws_clause()?;
        let body = self.constructor_body()?;
        Ok(ConstructorDeclaration::boxed(
            self.end_span(start),
            modifiers,
            type_params,
            name,
            params,
            throws,
            body,
            self,
        ))
    }

    pub(crate) fn compact_constructor_rest(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier>,
    ) -> Result<Box<'a, CompactConstructorDeclaration<'a>>> {
        let name = self.identifier_name("a compact constructor name")?;
        let body = self.constructor_body()?;
        Ok(CompactConstructorDeclaration::boxed(self.end_span(start), modifiers, name, body, self))
    }

    fn constructor_body(&mut self) -> Result<Block<'a>> {
        let start = self.cur_start();
        let mut seen_invocation = false;
        let statements = self.braced_list(
            "`{` to open a constructor body",
            "`}` to close the constructor body",
            |parser| {
                // JLS §8.8.7 allows constructor invocations after a prologue.
                if !parser.at_constructor_invocation() {
                    return parser.statement(StatementContext::StatementList);
                }
                if seen_invocation {
                    return Err(diagnostics::second_constructor_invocation(parser.cur().span));
                }
                let invocation = parser.constructor_invocation()?;
                seen_invocation = true;
                Ok(Statement::ConstructorInvocation(invocation))
            },
        )?;
        Ok(Block::new(self.end_span(start), statements, self))
    }

    fn at_constructor_invocation(&self) -> bool {
        if matches!(self.kind(), TokenKind::This | TokenKind::Super) {
            return self.nth_kind(1) == TokenKind::LParen;
        }
        if self.kind() == TokenKind::Lt
            && self.type_arguments_end_from(1).is_some_and(|end| {
                matches!(self.nth_kind(end), TokenKind::This | TokenKind::Super)
                    && self.nth_kind(end + 1) == TokenKind::LParen
            })
        {
            return true;
        }
        self.at_qualified_constructor_invocation()
    }

    /// Look ahead for a primary chain ending in `.[TypeArguments]super(...)`.
    /// Stop at top-level operators that cannot belong to the qualifier.
    fn at_qualified_constructor_invocation(&self) -> bool {
        if !self.kind().is_identifier()
            && !self.kind().is_literal()
            && !matches!(
                self.kind(),
                TokenKind::This | TokenKind::Super | TokenKind::New | TokenKind::LParen
            )
        {
            return false;
        }

        let mut n = 0usize;
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;
        let mut brace_depth = 0usize;
        loop {
            let at_top = paren_depth == 0 && bracket_depth == 0 && brace_depth == 0;
            match self.nth_kind(n) {
                TokenKind::Eof => return false,
                TokenKind::Dot if at_top => {
                    if self
                        .constructor_super_after_dot_from(n + 1)
                        .is_some_and(|super_at| self.nth_kind(super_at + 1) == TokenKind::LParen)
                    {
                        return n > 0;
                    }
                }
                TokenKind::Semicolon | TokenKind::RBrace if at_top => return false,
                kind if at_top && is_constructor_invocation_lookahead_boundary(kind) => {
                    return false;
                }
                TokenKind::LParen => paren_depth += 1,
                TokenKind::RParen => {
                    if paren_depth == 0 {
                        return false;
                    }
                    paren_depth -= 1;
                }
                TokenKind::LBracket => bracket_depth += 1,
                TokenKind::RBracket => {
                    if bracket_depth == 0 {
                        return false;
                    }
                    bracket_depth -= 1;
                }
                TokenKind::LBrace => brace_depth += 1,
                TokenKind::RBrace => {
                    if brace_depth == 0 {
                        return false;
                    }
                    brace_depth -= 1;
                }
                _ => {}
            }
            n += 1;
        }
    }

    /// Find `super` in `.super(...)` or `.<T>super(...)` after the dot.
    fn constructor_super_after_dot_from(&self, mut n: usize) -> Option<usize> {
        if self.nth_kind(n) == TokenKind::Lt {
            n = self.type_arguments_end_from(n + 1)?;
        }
        (self.nth_kind(n) == TokenKind::Super).then_some(n)
    }

    pub(crate) fn at_qualified_constructor_super_tail(&self) -> bool {
        self.kind() == TokenKind::Dot
            && self
                .constructor_super_after_dot_from(1)
                .is_some_and(|super_at| self.nth_kind(super_at + 1) == TokenKind::LParen)
    }

    fn constructor_invocation(&mut self) -> Result<Box<'a, ConstructorInvocation<'a>>> {
        let start = self.cur_start();
        let type_args;
        let (qualifier, kind) = if self.at_qualified_constructor_invocation() {
            let qualifier = self.constructor_invocation_qualifier()?;
            self.expect(TokenKind::Dot, "`.` before qualified `super`")?;
            type_args = self.type_arguments(false)?;
            self.expect(TokenKind::Super, "`super` after the qualifier")?;
            (Some(qualifier), ConstructorInvocationKind::Super)
        } else {
            type_args = self.type_arguments(false)?;
            let token = self.bump();
            let kind = match token.kind {
                TokenKind::This => ConstructorInvocationKind::This,
                TokenKind::Super => ConstructorInvocationKind::Super,
                _ => unreachable!("constructor invocation starts with this or super"),
            };
            (None, kind)
        };
        let args = self.argument_list()?;
        self.expect(TokenKind::Semicolon, "`;` after the constructor invocation")?;
        Ok(ConstructorInvocation::boxed(
            self.end_span(start),
            qualifier,
            type_args,
            kind,
            args,
            self,
        ))
    }

    fn constructor_invocation_qualifier(&mut self) -> Result<Expression<'a>> {
        let expr = self.primary_chain_stopping_before_constructor_super()?;
        if self.at_qualified_constructor_super_tail() {
            Ok(expr)
        } else {
            Err(diagnostics::expected_qualified_super(self.cur().span))
        }
    }

    fn formal_parameters(&mut self) -> Result<FormalParameters<'a>> {
        let open = self.expect(TokenKind::LParen, "`(` to open the parameter list")?;
        let mut receiver = None;
        let mut params = Vec::new_in(self);
        if self.kind() != TokenKind::RParen {
            loop {
                let start = self.cur_start();
                let modifiers = self.modifiers()?;
                let ty = self.ty()?;
                let varargs = if self.at_receiver_name() {
                    if receiver.is_some() || !params.is_empty() {
                        return Err(diagnostics::receiver_parameter_first(self.cur().span));
                    }
                    receiver = Some(self.receiver_parameter(start, modifiers, ty)?);
                    false
                } else {
                    let param =
                        self.formal_parameter(start, modifiers, ty.into(), "a parameter name")?;
                    let varargs = param.varargs;
                    params.push(param);
                    varargs
                };
                if self.eat(TokenKind::Comma).is_none() {
                    break;
                }
                if varargs {
                    return Err(diagnostics::varargs_parameter_last(self.cur().span));
                }
            }
        }
        self.expect_list_closing(
            TokenKind::RParen,
            Some("`,`"),
            "`)` to close the parameter list",
            open.span,
        )?;
        Ok(FormalParameters::new(self.end_span(open.span.start), receiver, params, self))
    }

    /// `this` or `Identifier . this` after a type.
    fn at_receiver_name(&self) -> bool {
        self.kind() == TokenKind::This
            || (self.kind().is_identifier()
                && self.nth_kind(1) == TokenKind::Dot
                && self.nth_kind(2) == TokenKind::This)
    }

    fn receiver_parameter(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier<'a>>,
        ty: Type<'a>,
    ) -> Result<Box<'a, ReceiverParameter<'a>>> {
        let qualifier = if self.kind() == TokenKind::This {
            None
        } else {
            let qualifier = self.identifier_name("a receiver qualifier")?;
            self.bump();
            Some(qualifier)
        };
        self.expect(TokenKind::This, "`this`")?;
        Ok(ReceiverParameter::boxed(self.end_span(start), modifiers, ty, qualifier, self))
    }

    /// Parse a parameter after its type.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    pub(crate) fn formal_parameter(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier<'a>>,
        ty: VariableType<'a>,
        what: &'static str,
    ) -> Result<FormalParameter<'a>> {
        let (varargs_annotations, varargs) = self.varargs_marker()?;
        let name = self.variable_declarator_id(what)?;
        let dims = self.parameter_dims(varargs, &name)?;
        Self::reject_var_dims(&ty, &dims)?;
        Ok(FormalParameter::new(
            self.end_span(start),
            modifiers,
            Some(ty),
            varargs,
            varargs_annotations,
            name,
            dims,
            self,
        ))
    }

    /// Leave forbidden post-name varargs dimensions for caller diagnostics (JLS §8.4.1).
    fn parameter_dims(
        &mut self,
        varargs: bool,
        name: &BindingIdentifier<'a>,
    ) -> Result<Vec<'a, ArrayTypeDimension<'a>>> {
        if varargs { Ok(Vec::new_in(self)) } else { self.variable_declarator_dims(name) }
    }

    /// Consume annotations only when followed by `...`.
    pub(crate) fn varargs_marker(&mut self) -> Result<(Vec<'a, Annotation<'a>>, bool)> {
        if self.kind_after_annotations() == TokenKind::Ellipsis {
            let annotations = self.annotations()?;
            self.bump();
            Ok((annotations, true))
        } else {
            Ok((Vec::new_in(self), false))
        }
    }

    fn throws_clause(&mut self) -> Result<Vec<'a, Type<'a>>> {
        if self.eat(TokenKind::Throws).is_some() {
            // Thrown types allow annotations, excluding array types (JLS §8.4.6).
            return self.separated_list(
                TokenKind::Comma,
                |parser| matches!(parser.kind(), TokenKind::LBrace | TokenKind::Semicolon),
                |parser| parser.class_type().map(Type::from),
            );
        }
        Ok(Vec::new_in(self))
    }
}

/// Stop qualifier lookahead at top-level operators.
/// Keep `<`, `>`, `?`, and `,` for explicit method type arguments.
fn is_constructor_invocation_lookahead_boundary(kind: TokenKind) -> bool {
    kind.is_assignment_operator()
        || kind.is_update_operator()
        || (kind.is_binary_operator() && !matches!(kind, TokenKind::Lt | TokenKind::Gt))
        || matches!(kind, TokenKind::Arrow | TokenKind::Colon | TokenKind::ColonColon)
}
