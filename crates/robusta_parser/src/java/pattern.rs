use crate::*;

impl<'a> Parser<'a> {
    pub(crate) fn at_pattern(&self) -> bool {
        self.at_record_pattern() || self.at_variable_declaration()
    }

    pub(crate) fn pattern(&mut self) -> Result<Pattern<'a>> {
        if self.at_record_pattern() {
            return Ok(Pattern::RecordPattern(self.record_pattern()?));
        }
        if self.at_variable_declaration() {
            return Ok(Pattern::TypePattern(self.type_pattern()?));
        }
        Err(diagnostics::expected_pattern(self.cur().span))
    }

    fn at_record_pattern(&self) -> bool {
        self.type_end_from(0)
            .is_some_and(|after_type| self.nth_kind(after_type) == TokenKind::LParen)
    }

    fn record_pattern(&mut self) -> Result<Box<'a, RecordPattern<'a>>> {
        let start = self.cur_start();
        let ty = self.ty()?;
        let open = self.expect(TokenKind::LParen, "`(` to open the record pattern")?.span;
        let components = self.delimited_list(
            TokenKind::RParen,
            "`)` to close the record pattern",
            open,
            Self::component_pattern,
        )?;
        Ok(RecordPattern::boxed(self.end_span(start), ty, components, self))
    }

    fn component_pattern(&mut self) -> Result<ComponentPattern<'a>> {
        if let Some(underscore) = self.eat(TokenKind::Underscore) {
            return Ok(ComponentPattern::new_match_all_pattern(underscore.span, self));
        }
        Ok(ComponentPattern::from(self.pattern()?))
    }

    pub(crate) fn type_pattern(&mut self) -> Result<Box<'a, TypePattern<'a>>> {
        let start = self.cur_start();
        let modifiers = self.modifiers()?;
        let ty = self.variable_type()?;
        let name = self.variable_declarator_id("a pattern variable name")?;
        let declarator = VariableDeclarator::new(name.span, name, Vec::new_in(self), None, self);
        let declaration = self.single_variable_declaration(start, modifiers, ty, declarator);
        Ok(TypePattern::boxed(declaration.span, declaration, self))
    }
}
