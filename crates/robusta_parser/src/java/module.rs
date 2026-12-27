use crate::*;

impl<'a> Parser<'a> {
    pub(crate) fn package_declaration(&mut self) -> PackageDeclaration<'a> {
        let start = self.cur_start();
        let annotations = self.annotations();
        self.expect(TokenKind::Package, "`package`");
        let name = self.name();
        self.expect(TokenKind::Semicolon, "`;` after the package name");
        PackageDeclaration::new(self.end_span(start), annotations, name, self)
    }

    pub(crate) fn import_declaration(&mut self) -> ImportDeclaration<'a> {
        let start = self.cur_start();
        self.expect(TokenKind::Import, "`import`");
        if self.kind() == TokenKind::Module && self.nth_kind(1).is_identifier() {
            self.bump();
            let name = self.name();
            self.expect(TokenKind::Semicolon, "`;` after the import");
            return ImportDeclaration::new(
                self.end_span(start),
                ImportKind::SingleModule,
                name,
                None,
                self,
            );
        }

        let is_static = self.eat(TokenKind::Static).is_some();
        let name = self.name();
        let is_on_demand = if self.eat(TokenKind::Dot).is_some() {
            self.expect(TokenKind::Star, "`*` in an on-demand import");
            true
        } else {
            false
        };
        self.expect(TokenKind::Semicolon, "`;` after the import");
        let kind = match (is_static, is_on_demand) {
            (false, false) => ImportKind::SingleType,
            (false, true) => ImportKind::TypeOnDemand,
            (true, false) => ImportKind::SingleStatic,
            (true, true) => ImportKind::StaticOnDemand,
        };
        let local = matches!(kind, ImportKind::SingleType | ImportKind::SingleStatic).then(|| {
            let last = name.last();
            self.binding(last.span, last.name)
        });
        ImportDeclaration::new(self.end_span(start), kind, name, local, self)
    }

    /// Whether an import, or a module declaration where the unit can hold one,
    /// follows the `;`s here. javac takes them up to `--release 20`.
    pub(crate) fn at_semicolons_before_import_or_module(&self, can_hold_module: bool) -> bool {
        let mut n = 0;
        while self.nth_kind(n) == TokenKind::Semicolon {
            n += 1;
        }
        n > 0
            && (self.nth_kind(n) == TokenKind::Import
                || (can_hold_module && self.at_module_declaration_from(n)))
    }

    /// Look ahead for `{Annotation} [open] module ModuleName {`.
    pub(crate) fn at_module_declaration(&self) -> bool {
        self.at_module_declaration_from(0)
    }

    fn at_module_declaration_from(&self, n: usize) -> bool {
        let mut n = self.annotations_end_from(n);
        if self.nth_kind(n) == TokenKind::Open {
            n += 1;
        }
        if self.nth_kind(n) != TokenKind::Module {
            return false;
        }
        let Some(after_name) = self.qualified_name_end_from(n + 1) else {
            return false;
        };
        self.nth_kind(after_name) == TokenKind::LBrace
    }

    pub(crate) fn qualified_name_end_from(&self, mut n: usize) -> Option<usize> {
        if !self.nth_kind(n).is_identifier() {
            return None;
        }
        n += 1;
        while self.nth_kind(n) == TokenKind::Dot && self.nth_kind(n + 1).is_identifier() {
            n += 2;
        }
        Some(n)
    }

    pub(crate) fn module_declaration(&mut self) -> ModuleDeclaration<'a> {
        let start = self.cur_start();
        let annotations = self.annotations();
        let is_open = self.eat(TokenKind::Open).is_some();
        if self.kind() != TokenKind::Module {
            return self.fatal_error(diagnostics::expected_module(self.cur().span));
        }
        self.bump();
        let name = self.name();
        let directives = self.braced_list(
            "`{` to open the module body",
            "`}` to close the module body",
            Self::module_directive,
        );
        ModuleDeclaration::new(self.end_span(start), annotations, is_open, name, directives, self)
    }

    fn module_directive(&mut self) -> ModuleDirective<'a> {
        // Directive keywords remain ordinary names elsewhere.
        if self.kind() == TokenKind::Requires {
            let start = self.cur_start();
            self.bump();
            let mut modifiers = Vec::new_in(self);
            let mut kinds = ModifierKinds::none();
            loop {
                // `static` is always a modifier here.
                let (span, kind) = if let Some(tok) = self.eat(TokenKind::Static) {
                    (tok.span, ModifierKind::Static)
                // `requires transitive;` names a module (JLS §7.7.1).
                } else if self.kind() == TokenKind::Transitive
                    && (self.nth_kind(1).is_identifier() || self.nth_kind(1) == TokenKind::Static)
                {
                    (self.bump().span, ModifierKind::Transitive)
                } else {
                    break;
                };
                let modifier = KeywordModifier::new(span, kind, self);
                self.check_modifier(kinds, modifier);
                kinds = kinds.with(kind);
                modifiers.push(modifier);
            }
            let name = self.name();
            self.expect(TokenKind::Semicolon, "`;` after a `requires` directive");
            ModuleDirective::new_requires_directive(self.end_span(start), modifiers, name, self)
        } else if self.kind() == TokenKind::Exports || self.kind() == TokenKind::Opens {
            let kind = if self.kind() == TokenKind::Exports {
                PackageDirectiveKind::Exports
            } else {
                PackageDirectiveKind::Opens
            };
            let start = self.cur_start();
            self.bump();
            let name = self.name();
            let mut targets = Vec::new_in(self);
            if self.kind() == TokenKind::To {
                self.bump();
                targets = self.separated_list(
                    TokenKind::Comma,
                    |parser| parser.kind() == TokenKind::Semicolon,
                    Self::name,
                );
            }
            self.expect(TokenKind::Semicolon, "`;` after the directive");
            ModuleDirective::new_package_directive(self.end_span(start), kind, name, targets, self)
        } else if self.kind() == TokenKind::Uses {
            let start = self.cur_start();
            self.bump();
            let name = self.type_name();
            self.expect(TokenKind::Semicolon, "`;` after a `uses` directive");
            ModuleDirective::new_uses_directive(self.end_span(start), name, self)
        } else if self.kind() == TokenKind::Provides {
            let start = self.cur_start();
            self.bump();
            let name = self.type_name();
            if self.kind() != TokenKind::With {
                return self.fatal_error(diagnostics::expected_provides_with(self.cur().span));
            }
            self.bump();
            let with = self.separated_list(
                TokenKind::Comma,
                |parser| parser.kind() == TokenKind::Semicolon,
                Self::type_name,
            );
            self.expect(TokenKind::Semicolon, "`;` after a `provides` directive");
            ModuleDirective::new_provides_directive(self.end_span(start), name, with, self)
        } else {
            self.fatal_error(diagnostics::expected_module_directive(self.cur().span))
        }
    }

    /// Parse a package, import, or module name, which is never looked up.
    fn name(&mut self) -> Name<'a> {
        let start = self.cur_start();
        let first = self.identifier_name("a name");
        let mut name = Name::Identifier(self.alloc(first));
        // Leave `.*` for on-demand imports.
        while self.kind() == TokenKind::Dot && self.nth_kind(1).is_identifier() {
            self.bump();
            let last = self.identifier_name("a name");
            name = Name::new_qualified_name(self.end_span(start), name, last, self);
        }
        name
    }
}
