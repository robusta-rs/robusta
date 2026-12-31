use super::VariableDeclarationParent;
use crate::*;

impl<'a> Parser<'a> {
    pub(crate) fn block(&mut self) -> Block<'a> {
        let start = self.cur_start();
        let statements =
            self.braced_list(|parser| parser.statement(StatementContext::StatementList));
        Block::new(self.end_span(start), statements, self)
    }

    /// Parse a statement, or in a [`StatementContext::StatementList`] also a local type or variable
    /// declaration (JLS §14.2, §14.5).
    pub(crate) fn statement(&mut self, context: StatementContext) -> Statement<'a> {
        let in_list = context == StatementContext::StatementList;
        match self.kind() {
            TokenKind::Semicolon => {
                let semi = self.bump();
                Statement::new_empty_statement(semi.span, self)
            }
            TokenKind::LBrace => {
                let block = self.block();
                Statement::Block(self.alloc(block))
            }
            TokenKind::If => self.if_statement(),
            TokenKind::Switch => self.switch_statement(),
            TokenKind::While => self.while_statement(),
            TokenKind::Do => self.do_statement(),
            TokenKind::For => self.for_statement(),
            TokenKind::Break => self.break_statement(),
            TokenKind::Continue => self.continue_statement(),
            TokenKind::Throw => self.throw_statement(),
            TokenKind::Assert => self.assert_statement(),
            TokenKind::Try => self.try_statement(),
            TokenKind::Return => self.return_statement(),
            TokenKind::Yield if self.at_yield_statement() => self.yield_statement(),
            TokenKind::At
            | TokenKind::Class
            | TokenKind::Interface
            | TokenKind::Enum
            | TokenKind::Record
            | TokenKind::Sealed
            | TokenKind::Non
            | TokenKind::Public
            | TokenKind::Protected
            | TokenKind::Private
            | TokenKind::Abstract
            | TokenKind::Default
            | TokenKind::Static
            | TokenKind::Final
            | TokenKind::Native
            | TokenKind::Strictfp
            | TokenKind::Synchronized
            | TokenKind::Transient
            | TokenKind::Volatile
                if self.at_type_declaration_start_with_modifiers() =>
            {
                let start = self.cur_start();
                let modifiers = self.modifiers();
                let declaration = self.local_type_declaration_rest(
                    start,
                    modifiers,
                    // JLS §14.3
                    ModifierKinds::new([
                        ModifierKind::Abstract,
                        ModifierKind::Final,
                        ModifierKind::Strictfp,
                    ]),
                );
                if !in_list {
                    self.embedded_type_declaration_error(&declaration);
                }
                Statement::from(declaration)
            }
            _ if in_list && self.at_variable_declaration() => {
                let declaration =
                    self.local_variable_declaration(VariableDeclarationParent::Statement);
                Statement::LocalVariable(self.alloc(declaration))
            }
            // After the declarations, since `synchronized` is also a modifier.
            TokenKind::Synchronized => self.synchronized_statement(),
            // `case` and `default` cannot be statement-label names.
            kind if kind.is_identifier() && self.nth_kind(1) == TokenKind::Colon => {
                self.labeled_statement()
            }
            _ => {
                let start = self.cur_start();
                let start_idx = self.idx;
                let expression = self.expression();
                self.require_statement_expression(&expression);
                self.expect(TokenKind::Semicolon);
                if !in_list
                    && self.has_fatal_error()
                    && let Some(declaration) = self.embedded_variable_declaration(start_idx)
                {
                    return declaration;
                }
                Statement::new_expression_statement(self.end_span(start), expression, self)
            }
        }
    }

    #[cold]
    fn embedded_type_declaration_error(&mut self, declaration: &LocalTypeDeclaration<'a>) {
        let error = match declaration {
            LocalTypeDeclaration::Class(class) => {
                diagnostics::class_declaration(Span::new(class.span.start, class.body.span.start))
            }
            _ => diagnostics::declaration_single_statement(declaration.span()),
        };
        self.record_error(error);
    }

    /// Parse and report a variable declaration at token `idx`, where no expression statement could
    /// be parsed. Checking only then spares valid bodies the lookahead.
    #[cold]
    fn embedded_variable_declaration(&mut self, idx: usize) -> Option<Statement<'a>> {
        let end_idx = std::mem::replace(&mut self.idx, idx);
        if !self.at_variable_declaration() {
            self.idx = end_idx;
            return None;
        }
        self.fatal_error = None;
        let declaration = self.local_variable_declaration(VariableDeclarationParent::Statement);
        self.record_error(diagnostics::variable_declaration_single_statement(declaration.span));
        Some(Statement::LocalVariable(self.alloc(declaration)))
    }

    /// Require [`Expression::is_statement_expression`] for statements and `for` lists (JLS §14.8).
    fn require_statement_expression(&mut self, expression: &Expression<'a>) {
        if !expression.is_statement_expression() {
            self.set_fatal_error(diagnostics::not_a_statement_expression(expression.span()));
        }
    }

    fn if_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.bump();
        let open = self.expect(TokenKind::LParen).span;
        let condition = self.expression();
        self.expect_closing(TokenKind::RParen, open);
        let then_branch = self.statement(StatementContext::Embedded);
        // `else` binds to the nearest unmatched `if`.
        let else_branch = if self.eat(TokenKind::Else).is_some() {
            Some(self.statement(StatementContext::Embedded))
        } else {
            None
        };
        Statement::new_if_statement(self.end_span(start), condition, then_branch, else_branch, self)
    }

    /// Parse arrow rules or colon cases (JLS §14.11).
    fn switch_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.bump();
        let (selector, cases) = self.switch_rest();
        Statement::new_switch_statement(self.end_span(start), selector, cases, self)
    }

    /// Parse the selector and block after `switch`, shared by the statement and expression.
    pub(crate) fn switch_rest(&mut self) -> (Expression<'a>, Vec<'a, SwitchItem<'a>>) {
        let open = self.expect(TokenKind::LParen).span;
        let selector = self.expression();
        self.expect_closing(TokenKind::RParen, open);
        let open = self.expect(TokenKind::LBrace).span;
        let cases = self.switch_cases();
        self.expect_closing(TokenKind::RBrace, open);
        (selector, cases)
    }

    fn switch_cases(&mut self) -> Vec<'a, SwitchItem<'a>> {
        if matches!(self.kind(), TokenKind::RBrace | TokenKind::Eof) {
            return Vec::new_in(self);
        }
        let start = self.cur_start();
        let first_label = self.switch_label();
        let is_rule = match self.kind() {
            TokenKind::Arrow => true,
            TokenKind::Colon => false,
            _ => {
                return self.fatal_error(diagnostics::expected_switch_label_end(self.cur().span));
            }
        };
        let first_case = if is_rule {
            self.switch_rule_after_label(start, first_label)
        } else {
            self.switch_case_after_label(start, first_label)
        };
        // A `switch` has at most one `default` label (JLS §14.11.1).
        // Track the first one and report only the first duplicate.
        let mut first_default = first_case.is_default().then(|| first_case.span());
        let mut reported_duplicate = false;
        let mut first_case = Some(first_case);
        self.collect_list(|parser| {
            if let Some(first_case) = first_case.take() {
                return Some(first_case);
            }
            while !matches!(parser.kind(), TokenKind::RBrace | TokenKind::Eof) {
                let case = if is_rule { parser.switch_rule() } else { parser.switch_case() };
                if parser.has_fatal_error() {
                    parser.recover_body_item(true);
                    continue;
                }
                if case.is_default() {
                    match first_default {
                        None => first_default = Some(case.span()),
                        Some(first_span) if !reported_duplicate => {
                            parser.record_error(diagnostics::switch_multiple_default(
                                first_span,
                                case.span(),
                            ));
                            reported_duplicate = true;
                        }
                        Some(_) => {}
                    }
                }
                return Some(case);
            }
            None
        })
    }

    fn switch_rule(&mut self) -> SwitchItem<'a> {
        let start = self.cur_start();
        let label = self.switch_label();
        self.switch_rule_after_label(start, label)
    }

    fn switch_rule_after_label(
        &mut self,
        start: u32,
        label: Option<SwitchLabel<'a>>,
    ) -> SwitchItem<'a> {
        self.expect(TokenKind::Arrow);
        let body = match self.kind() {
            TokenKind::LBrace => {
                let block = self.block();
                SwitchRuleBody::Block(self.alloc(block))
            }
            TokenKind::Throw => {
                let stmt = self.throw_statement();
                let Statement::Throw(throw_stmt) = stmt else {
                    unreachable!("throw_statement returns a throw statement");
                };
                SwitchRuleBody::Throw(throw_stmt)
            }
            _ => {
                let expression = self.expression();
                self.expect(TokenKind::Semicolon);
                SwitchRuleBody::from(expression)
            }
        };
        SwitchItem::new_switch_rule(self.end_span(start), label, body, self)
    }

    fn switch_case(&mut self) -> SwitchItem<'a> {
        let start = self.cur_start();
        let label = self.switch_label();
        self.switch_case_after_label(start, label)
    }

    /// Parse the statements up to the next label (JLS §14.11.1).
    fn switch_case_after_label(
        &mut self,
        start: u32,
        label: Option<SwitchLabel<'a>>,
    ) -> SwitchItem<'a> {
        self.expect(TokenKind::Colon);
        let statements =
            self.body_items(true, |parser| parser.statement(StatementContext::StatementList));
        SwitchItem::new_switch_case(self.end_span(start), label, statements, self)
    }

    /// Parse a label, `None` for `default`.
    fn switch_label(&mut self) -> Option<SwitchLabel<'a>> {
        match self.kind() {
            // `case (int) X -> 1` casts `X`.
            TokenKind::Case => Some(self.context_add(Context::CaseLabel, Self::case_label)),
            TokenKind::Default => {
                self.bump();
                None
            }
            _ => self.fatal_error(diagnostics::expected_switch_clause(self.cur().span)),
        }
    }

    /// Parse `case` alternatives using conditional expressions.
    /// Constant-expression validity requires semantic analysis.
    fn case_label(&mut self) -> SwitchLabel<'a> {
        let start = self.cur_start();
        self.bump();
        if self.at_pattern() {
            return self.case_pattern_label_after_case(start);
        }
        let mut first = true;
        let mut after_null = false;
        let mut has_default = false;
        let constants = self.collect_list(|parser| {
            if !first {
                parser.eat(TokenKind::Comma)?;
                if parser.kind() == TokenKind::Default {
                    let default = parser.bump();
                    if after_null {
                        has_default = true;
                    } else {
                        parser.set_fatal_error(diagnostics::default_only_with_null(default.span));
                    }
                    return None;
                }
            }
            let constant = parser.conditional_expression();
            after_null = first && matches!(constant, Expression::NullLiteral(_));
            first = false;
            Some(constant)
        });
        SwitchLabel::new_case_label(self.end_span(start), constants, has_default, self)
    }

    fn case_pattern_label_after_case(&mut self, start: u32) -> SwitchLabel<'a> {
        let mut first = true;
        let patterns = self.collect_list(|parser| {
            if !first {
                parser.eat(TokenKind::Comma)?;
                if !parser.at_pattern() {
                    let span = parser.cur().span;
                    parser.set_fatal_error(diagnostics::expected_case_pattern(span));
                    return None;
                }
            }
            first = false;
            Some(parser.pattern())
        });
        let guard = if self.kind() == TokenKind::When {
            self.bump();
            // Avoid reading `when b -> 1` as a lambda.
            Some(self.assignment_expression())
        } else {
            None
        };
        SwitchLabel::new_case_pattern_label(self.end_span(start), patterns, guard, self)
    }

    fn while_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.bump();
        let open = self.expect(TokenKind::LParen).span;
        let condition = self.expression();
        self.expect_closing(TokenKind::RParen, open);
        let body = self.statement(StatementContext::Embedded);
        Statement::new_while_statement(self.end_span(start), condition, body, self)
    }

    fn do_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.bump();
        let body = self.statement(StatementContext::Embedded);
        self.expect(TokenKind::While);
        let open = self.expect(TokenKind::LParen).span;
        let condition = self.expression();
        self.expect_closing(TokenKind::RParen, open);
        self.expect(TokenKind::Semicolon);
        Statement::new_do_statement(self.end_span(start), body, condition, self)
    }

    /// Parse basic or enhanced `for` (JLS §14.14).
    fn for_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.bump();
        let open = self.expect(TokenKind::LParen).span;
        let init = if self.kind() == TokenKind::Semicolon {
            None
        } else if self.at_variable_declaration() {
            let declaration = self.local_variable_declaration(VariableDeclarationParent::For);
            // After a single variable with an initializer, a `:` stands for a missing `;`.
            if self.kind() == TokenKind::Colon
                && !matches!(
                    declaration.declarators.as_slice(),
                    [VariableDeclarator { init: Some(_), .. }]
                )
            {
                return self.enhanced_for_rest(start, open, declaration);
            }
            Some(ForInit::Declaration(self.alloc(declaration)))
        } else {
            let expressions = self.statement_expression_list();
            Some(ForInit::Expressions(self.alloc(expressions)))
        };
        self.expect(TokenKind::Semicolon);
        let condition =
            if self.kind() == TokenKind::Semicolon { None } else { Some(self.expression()) };
        self.expect(TokenKind::Semicolon);
        let update = if self.kind() == TokenKind::RParen {
            None
        } else {
            Some(self.statement_expression_list())
        };
        self.expect_closing(TokenKind::RParen, open);
        let body = self.statement(StatementContext::Embedded);
        Statement::new_for_statement(self.end_span(start), init, condition, update, body, self)
    }

    /// Parse an enhanced `for` after its declaration.
    fn enhanced_for_rest(
        &mut self,
        start: u32,
        opening_span: Span,
        declaration: LocalVariableDeclaration<'a>,
    ) -> Statement<'a> {
        if declaration.declarators.len() > 1 {
            self.record_error(diagnostics::multiple_declarations_in_for_loop_head(
                declaration.span,
            ));
        }
        self.expect(TokenKind::Colon);
        let iterable = self.expression();
        self.expect_closing(TokenKind::RParen, opening_span);
        let body = self.statement(StatementContext::Embedded);
        Statement::new_enhanced_for_statement(
            self.end_span(start),
            declaration,
            iterable,
            body,
            self,
        )
    }

    /// Parse comma-separated `for` statement expressions (JLS §14.14.1).
    fn statement_expression_list(&mut self) -> StatementExpressionList<'a> {
        let start = self.cur_start();
        let mut finished = false;
        let expressions = self.collect_list(|parser| {
            if finished {
                return None;
            }
            let expression = parser.expression();
            parser.require_statement_expression(&expression);
            finished = parser.eat(TokenKind::Comma).is_none();
            Some(expression)
        });
        StatementExpressionList::new(self.end_span(start), expressions, self)
    }

    fn break_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.bump();
        let label =
            if self.kind().is_identifier() { Some(self.label_identifier("a label")) } else { None };
        self.expect(TokenKind::Semicolon);
        Statement::new_break_statement(self.end_span(start), label, self)
    }

    fn continue_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.bump();
        let label =
            if self.kind().is_identifier() { Some(self.label_identifier("a label")) } else { None };
        self.expect(TokenKind::Semicolon);
        Statement::new_continue_statement(self.end_span(start), label, self)
    }

    fn throw_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.bump();
        let value = self.expression();
        self.expect(TokenKind::Semicolon);
        Statement::new_throw_statement(self.end_span(start), value, self)
    }

    fn assert_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.bump();
        let condition = self.expression();
        let message =
            if self.eat(TokenKind::Colon).is_some() { Some(self.expression()) } else { None };
        self.expect(TokenKind::Semicolon);
        Statement::new_assert_statement(self.end_span(start), condition, message, self)
    }

    fn try_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.expect(TokenKind::Try);
        let (resources, resources_trailing_semicolon) = if self.kind() == TokenKind::LParen {
            self.resource_specification()
        } else {
            (Vec::new_in(self), false)
        };
        let block = self.block();
        let catches = self.collect_list(|parser| {
            (parser.kind() == TokenKind::Catch).then(|| parser.catch_clause())
        });
        let finally_block =
            if self.eat(TokenKind::Finally).is_some() { Some(self.block()) } else { None };
        // Only try-with-resources can omit both catch and finally (JLS §14.20).
        if resources.is_empty() && catches.is_empty() && finally_block.is_none() {
            return self.fatal_error(diagnostics::expected_catch_finally(block.span));
        }
        Statement::new_try_statement(
            self.end_span(start),
            resources,
            resources_trailing_semicolon,
            block,
            catches,
            finally_block,
            self,
        )
    }

    /// Parse resources, preserving a trailing semicolon (JLS §14.20.3).
    /// Return the resources and trailing-semicolon flag.
    fn resource_specification(&mut self) -> (Vec<'a, Resource<'a>>, bool) {
        let open = self.expect(TokenKind::LParen).span;
        let mut first = true;
        let mut trailing_semicolon = false;
        let resources = self.collect_list(|parser| {
            if !first {
                parser.eat(TokenKind::Semicolon)?;
                if parser.kind() == TokenKind::RParen {
                    trailing_semicolon = true;
                    return None;
                }
            }
            first = false;
            Some(parser.resource())
        });
        self.expect_list_closing(TokenKind::RParen, Some(TokenKind::Semicolon), open);
        (resources, trailing_semicolon)
    }

    /// Parse a resource declaration, name, or field access (JLS §14.20.3).
    fn resource(&mut self) -> Resource<'a> {
        if self.at_variable_declaration() {
            let start = self.cur_start();
            let modifiers = self.variable_modifiers();
            let ty = self.variable_type();
            let name = self.binding_identifier("the resource name");
            self.expect(TokenKind::Assign);
            let init = self.expression();
            let span = self.end_span(name.span.start);
            let declarator =
                VariableDeclarator::new(span, name, Vec::new_in(self), Some(init.into()), self);
            let declaration = self.single_variable_declaration(start, modifiers, ty, declarator);
            Resource::Declaration(self.alloc(declaration))
        } else {
            let expression = self.expression();
            let span = expression.span();
            match expression {
                Expression::Identifier(name) => Resource::Identifier(name),
                Expression::FieldAccess(access) => Resource::Field(access),
                _ => self.fatal_error(diagnostics::invalid_resource(span)),
            }
        }
    }

    fn catch_clause(&mut self) -> CatchClause<'a> {
        let start = self.cur_start();
        self.expect(TokenKind::Catch);
        let open = self.expect(TokenKind::LParen).span;
        let param = self.catch_parameter();
        self.expect_closing(TokenKind::RParen, open);
        let block = self.block();
        CatchClause::new(self.end_span(start), param, block, self)
    }

    /// Parse `{VariableModifier} CatchType VariableDeclaratorId` (JLS §14.20).
    fn catch_parameter(&mut self) -> CatchParameter<'a> {
        let start = self.cur_start();
        let modifiers = self.parameter_modifiers();
        let first = self.class_type();
        let ty = if self.kind() == TokenKind::Pipe {
            let types_start = first.span().start;
            let mut first = Some(first);
            let types = self.collect_list(|parser| {
                first.take().or_else(|| parser.eat(TokenKind::Pipe).map(|_| parser.class_type()))
            });
            CatchType::new_union_type(self.end_span(types_start), types, self)
        } else {
            CatchType::from(first)
        };
        let name = self.binding_identifier("the catch parameter name");
        CatchParameter::new(self.end_span(start), modifiers, ty, name, self)
    }

    fn synchronized_statement(&mut self) -> Statement<'a> {
        let start = self.cur_start();
        self.expect(TokenKind::Synchronized);
        let open = self.expect(TokenKind::LParen).span;
        let lock = self.expression();
        self.expect_closing(TokenKind::RParen, open);
        let body = self.block();
        Statement::new_synchronized_statement(self.end_span(start), lock, body, self)
    }

    fn return_statement(&mut self) -> Statement<'a> {
        let span = self.cur().span;
        self.bump();
        let value =
            if self.kind() == TokenKind::Semicolon { None } else { Some(self.expression()) };
        self.expect(TokenKind::Semicolon);
        if !self.ctx.has_return() {
            if self.ctx.has_switch_expression() {
                self.record_error(diagnostics::return_statement_in_switch_expression(span));
            } else {
                self.record_error(
                    diagnostics::return_statement_in_initializer_or_compact_constructor(span),
                );
            }
        }
        Statement::new_return_statement(self.end_span(span.start), value, self)
    }

    fn yield_statement(&mut self) -> Statement<'a> {
        let span = self.cur().span;
        self.bump();
        if !self.ctx.has_switch_expression() {
            self.record_error(diagnostics::yield_statement(span));
        }
        let value = self.expression();
        self.expect(TokenKind::Semicolon);
        Statement::new_yield_statement(self.end_span(span.start), value, self)
    }

    /// Check whether `yield` starts a yield statement instead of being a name.
    ///
    /// Before Java 14 it is an ordinary name, so outside a switch expression
    /// `yield x;` declares a variable and `yield(x);` calls a method.
    fn at_yield_statement(&self) -> bool {
        match self.nth_kind(1) {
            // `>` begins `>>=` and `>>>=`, which the lexer splits.
            TokenKind::Dot | TokenKind::LBracket | TokenKind::Colon | TokenKind::Gt => false,
            kind if kind.is_assignment_operator() => false,
            // `yield++;` updates a variable, while `yield ++x;` yields a value.
            kind if kind.is_update_operator() => self.nth_kind(2) != TokenKind::Semicolon,
            _ if self.ctx.has_yield() => true,
            TokenKind::LParen => false,
            _ => !self.at_variable_declaration(),
        }
    }

    fn labeled_statement(&mut self) -> Statement<'a> {
        let label = self.label_identifier("a label");
        self.expect(TokenKind::Colon);
        let statement = self.statement(StatementContext::Embedded);
        Statement::new_labeled_statement(self.end_span(label.span.start), label, statement, self)
    }
}
