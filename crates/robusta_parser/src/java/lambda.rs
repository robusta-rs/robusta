use crate::*;

impl<'a> Parser<'a> {
    /// Check for `name ->`, `_ ->`, or `(params) ->`.
    pub(crate) fn at_lambda(&self) -> bool {
        if self.in_case_label {
            return false;
        }
        match self.kind() {
            kind if kind.is_binding_identifier() => self.nth_kind(1) == TokenKind::Arrow,
            TokenKind::LParen => self.arrow_after_parens(),
            _ => false,
        }
    }

    /// Scan for `(...) ->`, stopping at non-parameter tokens.
    fn arrow_after_parens(&self) -> bool {
        let mut depth = 1u32;
        let mut n = 1;
        loop {
            match self.nth_kind(n) {
                // Annotation arguments may nest parentheses: `(@A(1) T x)`.
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return self.nth_kind(n + 1) == TokenKind::Arrow;
                    }
                }
                TokenKind::Eof => return false,
                // Annotation arguments allow arbitrary element values.
                _ if depth > 1 => {}
                // Contextual keywords can name parameters or types.
                kind if kind.is_binding_identifier() => {}
                TokenKind::Boolean
                | TokenKind::Byte
                | TokenKind::Char
                | TokenKind::Double
                | TokenKind::Float
                | TokenKind::Int
                | TokenKind::Long
                | TokenKind::Short
                | TokenKind::Dot
                | TokenKind::Comma
                | TokenKind::Lt
                | TokenKind::Gt
                | TokenKind::Ellipsis
                | TokenKind::LBracket
                | TokenKind::RBracket
                | TokenKind::Question
                | TokenKind::Extends
                | TokenKind::Super
                | TokenKind::At
                | TokenKind::Final => {}
                _ => return false,
            }
            n += 1;
        }
    }

    /// Parse `params -> body` after [`Self::at_lambda`] (JLS §15.27).
    pub(crate) fn lambda_expression(&mut self) -> Result<Expression<'a>> {
        let start = self.cur_start();
        let params = if self.kind().is_binding_identifier() {
            let param = self.concise_lambda_parameter()?;
            FormalParameters::new(param.span, None, [param], self)
        } else {
            self.lambda_parameters()?
        };
        self.expect(TokenKind::Arrow, "`->` after the lambda parameters")?;
        let body = if self.kind() == TokenKind::LBrace {
            let block = self.block()?;
            LambdaBody::Block(self.alloc(block))
        } else {
            LambdaBody::from(self.expression()?)
        };
        Ok(Expression::new_lambda_expression(self.end_span(start), params, body, self))
    }

    /// Parse parenthesized lambda parameters separately from the body, so nested lambdas
    /// do not keep this stack space.
    #[inline(never)]
    fn lambda_parameters(&mut self) -> Result<FormalParameters<'a>> {
        let open = self.expect(TokenKind::LParen, "`(` to open the lambda parameters")?.span;
        let mut varargs = false;
        let params = self.delimited_list(
            TokenKind::RParen,
            "`)` to close the lambda parameters",
            open,
            |parser| {
                if varargs {
                    return Err(diagnostics::lambda_varargs_parameter_last(parser.cur().span));
                }
                let param = parser.lambda_parameter()?;
                varargs = param.varargs;
                Ok(param)
            },
        )?;
        // JLS §15.27.1 forbids mixing typed and concise parameters.
        if let Some(first) = params.first() {
            let first_is_typed = first.ty.is_some();
            if let Some(mixed) = params.iter().find(|p| p.ty.is_some() != first_is_typed) {
                return Err(diagnostics::mixed_lambda_parameters(mixed.span));
            }
        }
        Ok(FormalParameters::new(self.end_span(open.start), None, params, self))
    }

    /// Parse a concise name or a typed parameter.
    fn lambda_parameter(&mut self) -> Result<FormalParameter<'a>> {
        if self.kind().is_binding_identifier()
            && matches!(self.nth_kind(1), TokenKind::Comma | TokenKind::RParen)
        {
            return self.concise_lambda_parameter();
        }
        let start = self.cur_start();
        let modifiers = self.modifiers()?;
        let ty = self.variable_type()?;
        if matches!(ty, VariableType::Var(_))
            && self.kind_after_annotations() == TokenKind::Ellipsis
        {
            return Err(diagnostics::var_varargs_parameter(ty.span()));
        }
        self.formal_parameter(start, modifiers, ty, "the lambda parameter name")
    }

    /// Parse a lambda parameter without a type.
    fn concise_lambda_parameter(&mut self) -> Result<FormalParameter<'a>> {
        let name = self.variable_declarator_id("a lambda parameter")?;
        Ok(FormalParameter::new(name.span, [], None, false, [], name, [], self))
    }
}
