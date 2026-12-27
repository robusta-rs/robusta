use crate::*;

impl<'a> Parser<'a> {
    pub(crate) fn at_pattern(&self) -> bool {
        self.at_record_pattern() || self.at_variable_declaration()
    }

    pub(crate) fn pattern(&mut self) -> Pattern<'a> {
        if self.at_record_pattern() {
            return Pattern::RecordPattern(self.record_pattern());
        }
        if self.at_variable_declaration() {
            return Pattern::TypePattern(self.type_pattern());
        }
        self.fatal_error(diagnostics::expected_pattern(self.cur().span))
    }

    fn at_record_pattern(&self) -> bool {
        self.type_end_from(0)
            .is_some_and(|after_type| self.nth_kind(after_type) == TokenKind::LParen)
    }

    fn record_pattern(&mut self) -> Box<'a, RecordPattern<'a>> {
        let start = self.cur_start();
        let ty = self.ty();
        let open = self.expect(TokenKind::LParen, "`(` to open the record pattern").span;
        let components = self.delimited_list(
            TokenKind::RParen,
            "`)` to close the record pattern",
            open,
            Self::component_pattern,
        );
        RecordPattern::boxed(self.end_span(start), ty, components, self)
    }

    fn component_pattern(&mut self) -> ComponentPattern<'a> {
        if let Some(underscore) = self.eat(TokenKind::Underscore) {
            return ComponentPattern::new_match_all_pattern(underscore.span, self);
        }
        ComponentPattern::from(self.pattern())
    }

    pub(crate) fn type_pattern(&mut self) -> Box<'a, TypePattern<'a>> {
        let start = self.cur_start();
        let modifiers = self.modifiers();
        let ty = self.variable_type();
        let name = self.binding_identifier("a pattern variable name");
        let declarator = VariableDeclarator::new(name.span, name, Vec::new_in(self), None, self);
        let declaration = self.single_variable_declaration(start, modifiers, ty, declarator);
        TypePattern::boxed(declaration.span, declaration, self)
    }
}
