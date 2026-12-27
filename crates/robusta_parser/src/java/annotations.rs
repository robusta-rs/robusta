use crate::*;

impl<'a> Parser<'a> {
    /// Find the end of an annotation at `n`, balancing argument parentheses.
    pub(crate) fn annotation_end_from(&self, mut n: usize) -> Option<usize> {
        if self.nth_kind(n) != TokenKind::At || !self.nth_kind(n + 1).is_identifier() {
            return None;
        }
        n += 2;
        while self.nth_kind(n) == TokenKind::Dot && self.nth_kind(n + 1).is_identifier() {
            n += 2;
        }
        if self.nth_kind(n) == TokenKind::LParen {
            let mut depth = 0usize;
            loop {
                match self.nth_kind(n) {
                    TokenKind::LParen => depth += 1,
                    TokenKind::RParen => {
                        depth -= 1;
                        n += 1;
                        if depth == 0 {
                            break;
                        }
                        continue;
                    }
                    TokenKind::Eof => return Some(n),
                    _ => {}
                }
                n += 1;
            }
        }
        Some(n)
    }

    /// Skip annotations starting at token `n`.
    pub(crate) fn annotations_end_from(&self, mut n: usize) -> usize {
        while let Some(next) = self.annotation_end_from(n) {
            n = next;
        }
        n
    }

    /// The kind of the token after any annotations.
    pub(crate) fn kind_after_annotations(&self) -> TokenKind {
        self.nth_kind(self.annotations_end_from(0))
    }

    /// Parse type-use annotations (JLS §4.11).
    pub(crate) fn annotations(&mut self) -> Vec<'a, Annotation<'a>> {
        self.collect_list(|parser| {
            (parser.kind() == TokenKind::At && parser.nth_kind(1).is_identifier())
                .then(|| parser.annotation())
        })
    }

    /// Parse an annotation (JLS §9.7). `@Foo()` differs from marker `@Foo`.
    pub(crate) fn annotation(&mut self) -> Annotation<'a> {
        let start = self.cur_start();
        self.expect(TokenKind::At);
        let name = self.type_name();
        let args = if let Some(open) = self.eat(TokenKind::LParen) {
            if self.kind().is_identifier() && self.nth_kind(1) == TokenKind::Assign {
                Some(self.delimited_list(TokenKind::RParen, open.span, |parser| {
                    AnnotationArgument::Pair(parser.element_value_pair())
                }))
            } else {
                let args = if self.kind() == TokenKind::RParen {
                    Vec::new_in(self)
                } else {
                    Vec::from_value_in(AnnotationArgument::from(self.element_value()), self)
                };
                self.expect_list_closing(TokenKind::RParen, None, open.span);
                Some(args)
            }
        } else {
            None
        };
        Annotation::new(self.end_span(start), name, args, self)
    }

    fn element_value_pair(&mut self) -> Box<'a, ElementValuePair<'a>> {
        let name = self.identifier_name("an annotation element name");
        self.expect(TokenKind::Assign);
        let value = self.element_value();
        ElementValuePair::boxed(self.end_span(name.span.start), name, value, self)
    }

    /// Parse an element value, excluding assignments (JLS §9.7.1).
    pub(crate) fn element_value(&mut self) -> ElementValue<'a> {
        match self.kind() {
            TokenKind::At => {
                let annotation = self.annotation();
                ElementValue::Annotation(self.alloc(annotation))
            }
            TokenKind::LBrace => ElementValue::Array(self.element_value_array_initializer()),
            _ => ElementValue::from(self.conditional_expression()),
        }
    }

    /// `{v, …}`, preserving an optional trailing comma.
    fn element_value_array_initializer(&mut self) -> Box<'a, ElementValueArrayInitializer<'a>> {
        let open = self.expect(TokenKind::LBrace).span;
        let mut trailing_comma = self.eat(TokenKind::Comma).is_some();
        let mut missing_comma = false;
        let values = self.collect_list(|parser| {
            if trailing_comma || missing_comma || parser.kind() == TokenKind::RBrace {
                return None;
            }
            let value = parser.element_value();
            missing_comma = parser.eat(TokenKind::Comma).is_none();
            trailing_comma = !missing_comma && parser.kind() == TokenKind::RBrace;
            Some(value)
        });
        self.expect_list_closing(
            TokenKind::RBrace,
            missing_comma.then_some(TokenKind::Comma),
            open,
        );
        let span = self.end_span(open.start);
        ElementValueArrayInitializer::boxed(span, values, trailing_comma, self)
    }
}
