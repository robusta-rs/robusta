use crate::*;

/// What the body that holds a member belongs to.
#[derive(Clone, Copy, Eq, PartialEq)]
enum MemberParent {
    Class,
    Enum,
    Record,
    Interface,
    CompactSource,
}

impl MemberParent {
    fn name_context(self) -> &'static str {
        match self {
            Self::Class | Self::Enum | Self::Record => "a member name",
            Self::Interface => "an interface member name",
            Self::CompactSource => "a compact source member name",
        }
    }

    fn type_params_allowed_on(self) -> &'static str {
        match self {
            Self::Class | Self::Enum | Self::Record => "methods and constructors",
            Self::Interface => "interface methods",
            Self::CompactSource => "methods",
        }
    }

    fn field_modifiers(self) -> ModifierKinds {
        match self {
            Self::Interface => CONSTANT_MODIFIERS,
            _ => FIELD_MODIFIERS,
        }
    }

    fn method_modifiers(self, kinds: ModifierKinds) -> ModifierKinds {
        match self {
            // An abstract method cannot be `strictfp`.
            Self::Interface if !kinds.intersects(INTERFACE_METHOD_BODY_KINDS) => {
                INTERFACE_METHOD_MODIFIERS
            }
            Self::Interface => INTERFACE_METHOD_MODIFIERS.with(ModifierKind::Strictfp),
            // JLS §8.10.3
            Self::Record => METHOD_MODIFIERS,
            _ => METHOD_MODIFIERS.with(ModifierKind::Native),
        }
    }

    fn constructor_modifiers(self) -> ModifierKinds {
        match self {
            // JLS §8.9.2
            Self::Enum => ModifierKinds::new([ModifierKind::Private]),
            _ => ACCESS_KINDS,
        }
    }
}

/// JLS §8.1.1, §9.1.1
const TOP_LEVEL_TYPE_MODIFIERS: ModifierKinds = ModifierKinds::new([
    ModifierKind::Public,
    ModifierKind::Abstract,
    ModifierKind::Final,
    ModifierKind::Sealed,
    ModifierKind::NonSealed,
    ModifierKind::Strictfp,
]);

/// JLS §8.5
const MEMBER_TYPE_MODIFIERS: ModifierKinds = TOP_LEVEL_TYPE_MODIFIERS
    .with(ModifierKind::Protected)
    .with(ModifierKind::Private)
    .with(ModifierKind::Static);

/// JLS §9.5
const INTERFACE_MEMBER_TYPE_MODIFIERS: ModifierKinds =
    TOP_LEVEL_TYPE_MODIFIERS.with(ModifierKind::Static);

/// JLS §8.3.1
const FIELD_MODIFIERS: ModifierKinds = ModifierKinds::new([
    ModifierKind::Public,
    ModifierKind::Protected,
    ModifierKind::Private,
    ModifierKind::Static,
    ModifierKind::Final,
    ModifierKind::Transient,
    ModifierKind::Volatile,
]);

/// JLS §9.3
const CONSTANT_MODIFIERS: ModifierKinds =
    ModifierKinds::new([ModifierKind::Public, ModifierKind::Static, ModifierKind::Final]);

/// JLS §8.4.3, without `native`.
const METHOD_MODIFIERS: ModifierKinds = ModifierKinds::new([
    ModifierKind::Public,
    ModifierKind::Protected,
    ModifierKind::Private,
    ModifierKind::Abstract,
    ModifierKind::Static,
    ModifierKind::Final,
    ModifierKind::Strictfp,
    ModifierKind::Synchronized,
]);

/// JLS §9.4, without `strictfp`.
const INTERFACE_METHOD_MODIFIERS: ModifierKinds =
    INTERFACE_METHOD_BODY_KINDS.with(ModifierKind::Public).with(ModifierKind::Abstract);

/// The modifiers of an interface method that has a body.
const INTERFACE_METHOD_BODY_KINDS: ModifierKinds =
    ModifierKinds::new([ModifierKind::Private, ModifierKind::Default, ModifierKind::Static]);

/// The types of a clause and the span of its keyword.
type ClauseWithKeywordSpan<'a, T> = (Span, Vec<'a, T>);

/// The clauses of a class or interface header (JLS §8.1, §9.1).
struct HeritageClauses<'a, T> {
    extends: Option<T>,
    implements: Option<ClauseWithKeywordSpan<'a, Type<'a>>>,
    permits: Option<ClauseWithKeywordSpan<'a, TypeName<'a>>>,
}

enum FieldOrMethodTail<'a> {
    Field(Box<'a, FieldDeclaration<'a>>),
    Method(Box<'a, MethodDeclaration<'a>>),
}

enum FieldOrAnnotationElementTail<'a> {
    Field(Box<'a, FieldDeclaration<'a>>),
    Element(Box<'a, AnnotationInterfaceElementDeclaration<'a>>),
}

impl<'a> Parser<'a> {
    pub(crate) fn compact_compilation_unit(&mut self) -> CompactCompilationUnit<'a> {
        let mut saw_method = false;
        let members = self.collect_list(|parser| {
            while parser.kind() != TokenKind::Eof {
                let member = parser.compact_source_member();
                if parser.has_fatal_error() {
                    parser.recover_body_item(false);
                    // Skip stray `}` in the implicit class body.
                    parser.eat(TokenKind::RBrace);
                    continue;
                }
                saw_method |= matches!(member, ClassMember::Method(_));
                return Some(member);
            }
            None
        });
        if !saw_method {
            return self.fatal_error(diagnostics::compact_source_without_method(self.cur().span));
        }
        let span = members.first().unwrap().span().cover(members.last().unwrap().span());
        // `compilation_unit` supplies the imports parsed before this body.
        CompactCompilationUnit::new(span, [], members, self)
    }

    /// Parse implicit class members, excluding constructors and initializers (JLS §8.1.8).
    fn compact_source_member(&mut self) -> ClassMember<'a> {
        let start = self.cur_start();
        if let Some(semi) = self.eat(TokenKind::Semicolon) {
            return ClassMember::new_empty_statement(semi.span, self);
        }
        if self.at_initializer_block() {
            return self.fatal_error(diagnostics::compact_source_initializer(self.cur().span));
        }
        let modifiers = self.modifiers();
        if self.at_type_declaration_start() {
            return ClassMember::from(self.type_declaration_rest(
                start,
                modifiers,
                MEMBER_TYPE_MODIFIERS,
            ));
        }
        let type_params = self.type_parameters();
        if self.kind().is_identifier() && self.nth_kind(1) == TokenKind::LParen {
            return self.fatal_error(diagnostics::compact_source_constructor(self.cur().span));
        }
        match self.field_or_method_tail(start, modifiers, type_params, MemberParent::CompactSource)
        {
            FieldOrMethodTail::Field(field) => ClassMember::Field(field),
            FieldOrMethodTail::Method(method) => ClassMember::Method(method),
        }
    }

    pub(crate) fn type_declaration(&mut self) -> TypeDeclaration<'a> {
        let start = self.cur_start();
        let modifiers = self.modifiers();
        self.type_declaration_rest(start, modifiers, TOP_LEVEL_TYPE_MODIFIERS)
    }

    /// Parse a type declaration after its modifiers.
    fn type_declaration_rest(
        &mut self,
        start: u32,
        modifiers: Modifiers<'a>,
        allowed_modifiers: ModifierKinds,
    ) -> TypeDeclaration<'a> {
        match self.kind() {
            TokenKind::Class | TokenKind::Interface | TokenKind::Enum | TokenKind::Record => {
                TypeDeclaration::from(self.local_type_declaration_rest(
                    start,
                    modifiers,
                    allowed_modifiers,
                ))
            }
            TokenKind::At if self.nth_kind(1) == TokenKind::Interface => {
                self.verify_type_modifiers(&modifiers, allowed_modifiers);
                TypeDeclaration::AnnotationInterface(
                    self.annotation_interface_declaration(start, modifiers.list),
                )
            }
            _ => self.fatal_error(diagnostics::expected_type_declaration(self.cur().span)),
        }
    }

    fn class_declaration(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier<'a>>,
    ) -> Box<'a, ClassDeclaration<'a>> {
        self.expect(TokenKind::Class);
        let name = self.binding_identifier("a class name");
        let type_params = self.type_parameters();
        let HeritageClauses { extends, implements, permits } =
            self.heritage_clauses(Self::class_extends_clause);
        let body = self.type_body();

        ClassDeclaration::boxed(
            self.end_span(start),
            modifiers,
            name,
            type_params,
            extends,
            self.clause_types(implements),
            self.clause_types(permits),
            body,
            self,
        )
    }

    /// Parse interface members separately from class members (JLS §9.1).
    fn interface_declaration(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier<'a>>,
    ) -> Box<'a, InterfaceDeclaration<'a>> {
        self.expect(TokenKind::Interface);
        let name = self.binding_identifier("an interface name");
        let type_params = self.type_parameters();
        let HeritageClauses { extends, implements, permits } =
            self.heritage_clauses(Self::interface_extends_clause);
        let body = self.interface_body();
        if let Some((implements_span, _)) = implements {
            self.record_error(diagnostics::interface_implements(implements_span));
        }

        InterfaceDeclaration::boxed(
            self.end_span(start),
            modifiers,
            name,
            type_params,
            extends.unwrap_or_else(|| Vec::new_in(self)),
            self.clause_types(permits),
            body,
            self,
        )
    }

    /// Parse constants, then class members after `;` (JLS §8.9).
    fn enum_declaration(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier<'a>>,
    ) -> Box<'a, EnumDeclaration<'a>> {
        self.expect(TokenKind::Enum);
        let name = self.binding_identifier("an enum name");
        let interfaces = self.implements_clause();
        let body = self.enum_body();

        EnumDeclaration::boxed(self.end_span(start), modifiers, name, interfaces, body, self)
    }

    /// Parse a record, allowing compact constructors (JLS §8.10).
    fn record_declaration(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier<'a>>,
    ) -> Box<'a, RecordDeclaration<'a>> {
        self.expect(TokenKind::Record);
        let name = self.binding_identifier("a record name");
        let type_params = self.type_parameters();
        let header = self.record_header();
        let interfaces = self.implements_clause();
        let body = self.record_body();

        RecordDeclaration::boxed(
            self.end_span(start),
            modifiers,
            name,
            type_params,
            header,
            interfaces,
            body,
            self,
        )
    }

    fn record_header(&mut self) -> RecordHeader<'a> {
        let open = self.expect(TokenKind::LParen);
        let mut varargs = false;
        let components = self.delimited_list(TokenKind::RParen, open.span, |parser| {
            if varargs {
                return parser.fatal_error(diagnostics::varargs_component_last(parser.cur().span));
            }
            let component = parser.record_component();
            varargs = component.varargs;
            component
        });
        RecordHeader::new(self.end_span(open.span.start), components, self)
    }

    fn record_component(&mut self) -> RecordComponent<'a> {
        let start = self.cur_start();
        let modifiers = self.record_component_modifiers();
        let ty = self.ty();
        let (varargs_annotations, varargs) = self.varargs_marker();
        // No Java release has both records and `_` as an ordinary name.
        if self.kind() == TokenKind::Underscore {
            return self
                .fatal_error(diagnostics::expected("a record component name", self.cur().span));
        }
        let name = self.binding_identifier("a record component name");
        RecordComponent::new(
            self.end_span(start),
            modifiers,
            ty,
            varargs,
            varargs_annotations,
            name,
            self,
        )
    }

    /// Parse the clauses of a class or interface header, reporting those repeated or out of order.
    fn heritage_clauses<T>(
        &mut self,
        mut parse_extends_clause: impl FnMut(&mut Self) -> T,
    ) -> HeritageClauses<'a, T> {
        let mut clauses = HeritageClauses { extends: None, implements: None, permits: None };
        loop {
            let Token { kind, span } = self.cur();
            match kind {
                TokenKind::Extends => {
                    if clauses.extends.is_some() {
                        self.record_error(diagnostics::extends_clause_already_seen(span));
                    } else if let Some((implements_span, _)) = clauses.implements {
                        self.record_error(diagnostics::clause_must_precede(
                            kind,
                            TokenKind::Implements,
                            span,
                            implements_span,
                        ));
                    } else if let Some((permits_span, _)) = clauses.permits {
                        self.record_error(diagnostics::clause_must_precede(
                            kind,
                            TokenKind::Permits,
                            span,
                            permits_span,
                        ));
                    }
                    let extends = parse_extends_clause(self);
                    clauses.extends.get_or_insert(extends);
                }
                TokenKind::Implements => {
                    if clauses.implements.is_none()
                        && let Some((permits_span, _)) = clauses.permits
                    {
                        self.record_error(diagnostics::clause_must_precede(
                            kind,
                            TokenKind::Permits,
                            span,
                            permits_span,
                        ));
                    }
                    self.type_list_clause(&mut clauses.implements, Self::interface_type);
                }
                TokenKind::Permits => {
                    self.type_list_clause(&mut clauses.permits, Self::type_name);
                }
                _ => return clauses,
            }
        }
    }

    /// Parse the superclass, reporting each class after it.
    fn class_extends_clause(&mut self) -> Type<'a> {
        self.expect(TokenKind::Extends);
        let superclass = self.class_type();
        while self.eat(TokenKind::Comma).is_some() {
            let span = self.class_type().span();
            self.record_error(diagnostics::classes_can_only_extend_single_class(span));
        }
        Type::from(superclass)
    }

    fn interface_extends_clause(&mut self) -> Vec<'a, Type<'a>> {
        self.expect(TokenKind::Extends);
        self.separated_list(TokenKind::Comma, Self::at_clause_end, Self::interface_type)
    }

    /// Parse the `implements` clause of an enum or record.
    fn implements_clause(&mut self) -> Vec<'a, Type<'a>> {
        let mut implements = None;
        while self.kind() == TokenKind::Implements {
            self.type_list_clause(&mut implements, Self::interface_type);
        }
        self.clause_types(implements)
    }

    /// Parse an `implements` or `permits` clause, adding its types to those of an earlier one.
    fn type_list_clause<T>(
        &mut self,
        clause: &mut Option<ClauseWithKeywordSpan<'a, T>>,
        parse_type: impl FnMut(&mut Self) -> T,
    ) {
        let Token { kind, span } = self.bump();
        if let Some((seen_span, _)) = clause {
            self.record_error(diagnostics::clause_already_seen(kind, span, *seen_span));
        }
        let types = self.separated_list(TokenKind::Comma, Self::at_clause_end, parse_type);
        match clause {
            Some((_, seen_types)) => seen_types.extend(types),
            None => *clause = Some((span, types)),
        }
    }

    fn clause_types<T>(&self, clause: Option<ClauseWithKeywordSpan<'a, T>>) -> Vec<'a, T> {
        clause.map_or_else(|| Vec::new_in(self), |(_, types)| types)
    }

    fn at_clause_end(&self) -> bool {
        matches!(
            self.kind(),
            TokenKind::Extends | TokenKind::Implements | TokenKind::Permits | TokenKind::LBrace
        )
    }

    fn interface_type(&mut self) -> Type<'a> {
        Type::from(self.class_type())
    }

    fn enum_body(&mut self) -> EnumBody<'a> {
        let open = self.expect(TokenKind::LBrace).span;
        let only_comma = self.eat(TokenKind::Comma).is_some();
        let mut missing_comma = false;
        let constants = self.collect_list(|parser| {
            if only_comma
                || missing_comma
                || matches!(parser.kind(), TokenKind::Semicolon | TokenKind::RBrace)
            {
                return None;
            }
            let constant = parser.enum_constant();
            missing_comma = parser.eat(TokenKind::Comma).is_none();
            Some(constant)
        });

        let has_body_semicolon = self.eat(TokenKind::Semicolon).is_some();
        let members = if has_body_semicolon {
            self.body_items(false, Self::enum_member)
        } else {
            Vec::new_in(self)
        };

        // After `;` the body is a member list; before it, a list of constants.
        if has_body_semicolon {
            self.expect_closing(TokenKind::RBrace, open);
        } else if missing_comma && !matches!(self.kind(), TokenKind::RBrace | TokenKind::Eof) {
            let Token { kind, span } = self.cur();
            self.set_fatal_error(diagnostics::expected_enum_constants_end(kind, span, open));
        } else {
            self.expect_list_closing(TokenKind::RBrace, None, open);
        }
        EnumBody::new(self.end_span(open.start), constants, has_body_semicolon, members, self)
    }

    fn enum_constant(&mut self) -> EnumConstant<'a> {
        let start = self.cur_start();
        let modifiers = self.enum_constant_modifiers();
        let name = self.binding_identifier("an enum constant name");
        let args = if self.kind() == TokenKind::LParen { Some(self.argument_list()) } else { None };
        let body = if self.kind() == TokenKind::LBrace { Some(self.type_body()) } else { None };
        EnumConstant::new(self.end_span(start), modifiers, name, args, body, self)
    }

    /// Parse `@interface`, allowing element defaults (JLS §9.6).
    fn annotation_interface_declaration(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier<'a>>,
    ) -> Box<'a, AnnotationInterfaceDeclaration<'a>> {
        self.expect(TokenKind::At);
        self.expect(TokenKind::Interface);
        let name = self.binding_identifier("an annotation interface name");
        let body = self.annotation_interface_body();

        AnnotationInterfaceDeclaration::boxed(self.end_span(start), modifiers, name, body, self)
    }

    fn annotation_interface_body(&mut self) -> AnnotationInterfaceBody<'a> {
        let start = self.cur_start();
        let members = self.braced_list(Self::annotation_interface_member);
        AnnotationInterfaceBody::new(self.end_span(start), members, self)
    }

    fn annotation_interface_member(&mut self) -> AnnotationInterfaceMember<'a> {
        let start = self.cur_start();
        if let Some(semi) = self.eat(TokenKind::Semicolon) {
            return AnnotationInterfaceMember::new_empty_statement(semi.span, self);
        }
        let modifiers = self.modifiers();
        if self.at_type_declaration_start() {
            return AnnotationInterfaceMember::from(self.type_declaration_rest(
                start,
                modifiers,
                INTERFACE_MEMBER_TYPE_MODIFIERS,
            ));
        }
        let ty = self.ty();
        match self.field_or_annotation_element_tail(
            start,
            modifiers,
            ty,
            "an annotation interface member name",
        ) {
            FieldOrAnnotationElementTail::Field(field) => AnnotationInterfaceMember::Field(field),
            FieldOrAnnotationElementTail::Element(element) => {
                AnnotationInterfaceMember::Element(element)
            }
        }
    }

    fn annotation_interface_element_rest(
        &mut self,
        start: u32,
        modifiers: Vec<'a, Modifier<'a>>,
        ty: Type<'a>,
        name: BindingIdentifier<'a>,
    ) -> Box<'a, AnnotationInterfaceElementDeclaration<'a>> {
        self.expect(TokenKind::LParen);
        self.expect(TokenKind::RParen);
        let post_paren_dimensions = self.array_type_dimensions();
        let default_value =
            if self.eat(TokenKind::Default).is_some() { Some(self.element_value()) } else { None };
        self.expect(TokenKind::Semicolon);
        AnnotationInterfaceElementDeclaration::boxed(
            self.end_span(start),
            modifiers,
            ty,
            name,
            post_paren_dimensions,
            default_value,
            self,
        )
    }

    fn interface_body(&mut self) -> InterfaceBody<'a> {
        let start = self.cur_start();
        let members = self.braced_list(Self::interface_member);
        InterfaceBody::new(self.end_span(start), members, self)
    }

    fn interface_member(&mut self) -> InterfaceMember<'a> {
        let start = self.cur_start();
        if let Some(semi) = self.eat(TokenKind::Semicolon) {
            return InterfaceMember::new_empty_statement(semi.span, self);
        }
        if self.at_initializer_block() {
            return self.fatal_error(diagnostics::interface_initializer(self.cur().span));
        }

        let modifiers = self.modifiers();
        if self.at_type_declaration_start() {
            return InterfaceMember::from(self.type_declaration_rest(
                start,
                modifiers,
                INTERFACE_MEMBER_TYPE_MODIFIERS,
            ));
        }
        let type_params = self.type_parameters();
        if self.kind().is_identifier() && self.nth_kind(1) == TokenKind::LParen {
            return self.fatal_error(diagnostics::interface_constructor(self.cur().span));
        }
        match self.field_or_method_tail(start, modifiers, type_params, MemberParent::Interface) {
            FieldOrMethodTail::Field(field) => InterfaceMember::Constant(field),
            FieldOrMethodTail::Method(method) => InterfaceMember::Method(method),
        }
    }

    /// Parse a class body, which an enum constant or anonymous class also has.
    pub(crate) fn type_body(&mut self) -> ClassBody<'a> {
        let start = self.cur_start();
        let members = self.braced_list(Self::class_member);
        ClassBody::new(self.end_span(start), members, self)
    }

    /// Parse class members and compact constructors.
    fn record_body(&mut self) -> ClassBody<'a> {
        let start = self.cur_start();
        let members = self.braced_list(Self::record_member);
        ClassBody::new(self.end_span(start), members, self)
    }

    fn at_type_declaration_start(&self) -> bool {
        self.is_type_declaration_start_at(0)
    }

    pub(crate) fn is_type_declaration_start_at(&self, n: usize) -> bool {
        matches!(self.nth_kind(n), TokenKind::Class | TokenKind::Interface | TokenKind::Enum)
            || self.is_record_declaration_start_at(n)
            || (self.nth_kind(n) == TokenKind::At && self.nth_kind(n + 1) == TokenKind::Interface)
    }

    fn is_record_declaration_start_at(&self, n: usize) -> bool {
        // `record _()` declares a method, since no Java release allows a record named `_`.
        if self.nth_kind(n) != TokenKind::Record
            || !self.nth_kind(n + 1).is_identifier()
            || self.nth_kind(n + 1) == TokenKind::Underscore
        {
            return false;
        }
        let mut after_name = n + 2;
        if self.nth_kind(after_name) == TokenKind::Lt {
            let Some(after_params) = self.balanced_type_parameter_list_end_from(after_name) else {
                return false;
            };
            after_name = after_params;
        }
        self.nth_kind(after_name) == TokenKind::LParen
    }

    fn balanced_type_parameter_list_end_from(&self, mut n: usize) -> Option<usize> {
        debug_assert_eq!(self.nth_kind(n), TokenKind::Lt);
        let mut depth = 0usize;
        loop {
            match self.nth_kind(n) {
                TokenKind::Lt => depth += 1,
                TokenKind::Gt => {
                    depth -= 1;
                    n += 1;
                    if depth == 0 {
                        return Some(n);
                    }
                    continue;
                }
                TokenKind::Eof => return None,
                _ => {}
            }
            n += 1;
        }
    }

    /// Check the modifiers of the type declared here against what its place allows.
    fn verify_type_modifiers(&mut self, modifiers: &Modifiers<'a>, allowed: ModifierKinds) {
        let allowed_on_kind = match self.kind() {
            TokenKind::Class => ModifierKinds::all_except([]),
            TokenKind::Interface => ModifierKinds::all_except([ModifierKind::Final]),
            // JLS §8.10
            TokenKind::Record => ModifierKinds::all_except([
                ModifierKind::Abstract,
                ModifierKind::Sealed,
                ModifierKind::NonSealed,
            ]),
            // JLS §8.9
            TokenKind::Enum => ModifierKinds::all_except([
                ModifierKind::Abstract,
                ModifierKind::Final,
                ModifierKind::Sealed,
                ModifierKind::NonSealed,
            ]),
            // JLS §9.6
            _ => ModifierKinds::all_except([
                ModifierKind::Final,
                ModifierKind::Sealed,
                ModifierKind::NonSealed,
            ]),
        };
        self.verify_modifiers(
            modifiers,
            allowed.intersection(allowed_on_kind),
            diagnostics::modifier_cannot_be_used_here,
        );
    }

    /// Parse a local type, excluding annotation interfaces (JLS §14.3).
    pub(crate) fn local_type_declaration_rest(
        &mut self,
        start: u32,
        modifiers: Modifiers<'a>,
        allowed_modifiers: ModifierKinds,
    ) -> LocalTypeDeclaration<'a> {
        self.verify_type_modifiers(&modifiers, allowed_modifiers);
        match self.kind() {
            TokenKind::Class => {
                LocalTypeDeclaration::Class(self.class_declaration(start, modifiers.list))
            }
            TokenKind::Interface => {
                LocalTypeDeclaration::Interface(self.interface_declaration(start, modifiers.list))
            }
            TokenKind::Enum => {
                LocalTypeDeclaration::Enum(self.enum_declaration(start, modifiers.list))
            }
            TokenKind::Record => {
                LocalTypeDeclaration::Record(self.record_declaration(start, modifiers.list))
            }
            _ => self.fatal_error(diagnostics::expected_local_type_declaration(self.cur().span)),
        }
    }

    fn class_member(&mut self) -> ClassMember<'a> {
        self.class_like_member(MemberParent::Class)
    }

    fn enum_member(&mut self) -> ClassMember<'a> {
        self.class_like_member(MemberParent::Enum)
    }

    fn record_member(&mut self) -> ClassMember<'a> {
        self.class_like_member(MemberParent::Record)
    }

    fn class_like_member(&mut self, parent: MemberParent) -> ClassMember<'a> {
        let start = self.cur_start();
        if let Some(semi) = self.eat(TokenKind::Semicolon) {
            return ClassMember::new_empty_statement(semi.span, self);
        }
        // Initializer blocks have no declarator (JLS §8.6, §8.7).
        if self.at_initializer_block() {
            return ClassMember::Initializer(self.initializer_block());
        }
        let modifiers = self.modifiers();
        // Member types start with their declaration keyword.
        if self.at_type_declaration_start() {
            return ClassMember::from(self.type_declaration_rest(
                start,
                modifiers,
                MEMBER_TYPE_MODIFIERS,
            ));
        }
        if parent == MemberParent::Record
            && self.kind().is_identifier()
            && self.nth_kind(1) == TokenKind::LBrace
        {
            self.verify_modifiers(
                &modifiers,
                parent.constructor_modifiers(),
                diagnostics::modifier_cannot_be_used_here,
            );
            return ClassMember::CompactConstructor(
                self.compact_constructor_rest(start, modifiers.list),
            );
        }
        let type_params = self.type_parameters();
        // Constructors omit the return type before `(`.
        if self.kind().is_identifier() && self.nth_kind(1) == TokenKind::LParen {
            self.verify_modifiers(
                &modifiers,
                parent.constructor_modifiers(),
                diagnostics::modifier_cannot_be_used_here,
            );
            let ctor = self.constructor_rest(start, modifiers.list, type_params);
            return ClassMember::Constructor(ctor);
        }
        match self.field_or_method_tail(start, modifiers, type_params, parent) {
            FieldOrMethodTail::Field(field) => ClassMember::Field(field),
            FieldOrMethodTail::Method(method) => ClassMember::Method(method),
        }
    }

    fn field_or_method_tail(
        &mut self,
        start: u32,
        modifiers: Modifiers<'a>,
        type_params: Option<Box<'a, TypeParameters<'a>>>,
        parent: MemberParent,
    ) -> FieldOrMethodTail<'a> {
        let ty = self.method_result();
        let name = self.binding_identifier(parent.name_context());
        if self.kind() == TokenKind::LParen {
            self.verify_modifiers(
                &modifiers,
                parent.method_modifiers(modifiers.kinds),
                diagnostics::modifier_cannot_be_used_here,
            );
            let method = self.method_rest(start, modifiers.list, type_params, ty, name);
            self.check_method_body(&method, modifiers.kinds, parent);
            FieldOrMethodTail::Method(method)
        } else {
            self.verify_modifiers(
                &modifiers,
                parent.field_modifiers(),
                diagnostics::modifier_cannot_be_used_here,
            );
            let ty = self.field_type(ty);
            self.reject_field_type_params(type_params.as_deref(), parent.type_params_allowed_on());
            FieldOrMethodTail::Field(self.field_rest(start, modifiers.list, ty, name))
        }
    }

    /// Report the body of a method that cannot have one (JLS §8.4.7, §9.4.3).
    fn check_method_body(
        &mut self,
        method: &MethodDeclaration<'a>,
        kinds: ModifierKinds,
        parent: MemberParent,
    ) {
        if method.body.is_none() {
            return;
        }
        let BindingIdentifier { name, span, .. } = method.name;
        if let Some(modifier) =
            [ModifierKind::Abstract, ModifierKind::Native].into_iter().find(|&k| kinds.contains(k))
        {
            self.record_error(diagnostics::method_cannot_have_implementation(name, modifier, span));
        } else if parent == MemberParent::Interface
            && !kinds.intersects(INTERFACE_METHOD_BODY_KINDS)
        {
            self.record_error(diagnostics::interface_method_cannot_have_implementation(name, span));
        }
    }

    fn field_type(&mut self, ty: MethodResult<'a>) -> Type<'a> {
        let span = ty.span();
        Type::try_from(ty)
            .unwrap_or_else(|()| self.fatal_error(diagnostics::void_not_allowed(span)))
    }

    fn field_or_annotation_element_tail(
        &mut self,
        start: u32,
        modifiers: Modifiers<'a>,
        ty: Type<'a>,
        name_context: &'static str,
    ) -> FieldOrAnnotationElementTail<'a> {
        let name = self.binding_identifier(name_context);
        if self.kind() == TokenKind::LParen {
            // JLS §9.6.1
            self.verify_modifiers(
                &modifiers,
                ModifierKinds::new([ModifierKind::Public, ModifierKind::Abstract]),
                diagnostics::modifier_cannot_be_used_here,
            );
            let element = self.annotation_interface_element_rest(start, modifiers.list, ty, name);
            FieldOrAnnotationElementTail::Element(element)
        } else {
            self.verify_modifiers(
                &modifiers,
                CONSTANT_MODIFIERS,
                diagnostics::modifier_cannot_be_used_here,
            );
            FieldOrAnnotationElementTail::Field(self.field_rest(start, modifiers.list, ty, name))
        }
    }

    fn reject_field_type_params(
        &mut self,
        type_params: Option<&TypeParameters<'a>>,
        allowed_on: &'static str,
    ) {
        if let Some(first) = type_params.and_then(|list| list.params.first()) {
            let error = diagnostics::field_cannot_have_type_parameters(allowed_on, first.span);
            self.set_fatal_error(error);
        }
    }

    fn at_initializer_block(&self) -> bool {
        self.kind() == TokenKind::LBrace
            || (self.kind() == TokenKind::Static && self.nth_kind(1) == TokenKind::LBrace)
    }

    /// Parse `{ … }` or `static { … }`.
    fn initializer_block(&mut self) -> Box<'a, InitializerBlock<'a>> {
        let start = self.cur_start();
        let is_static = self.eat(TokenKind::Static).is_some();
        let block = self.context_remove(Context::Return | Context::SwitchExpression, Self::block);
        InitializerBlock::boxed(self.end_span(start), is_static, block, self)
    }
}
