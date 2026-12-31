// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_parser/src/modifiers.rs

use std::fmt::{self, Display};

use super::*;

/// The modifiers before a declaration.
pub struct Modifiers<'a> {
    /// The kinds of the keywords in `list`.
    pub kinds: ModifierKinds,
    pub list: Vec<'a, Modifier<'a>>,
}

#[derive(Clone, Copy)]
enum ModifierContext {
    Declaration,
    RecordComponent,
    EnumConstant,
}

/// A set of modifier kinds, stored as a bitfield.
#[derive(Debug, Clone, Copy)]
pub struct ModifierKinds(u16);

impl ModifierKinds {
    pub const fn none() -> Self {
        Self(0)
    }

    pub const fn new<const N: usize>(kinds: [ModifierKind; N]) -> Self {
        let mut out = Self::none();
        let mut i = 0;
        while i < N {
            out = out.with(kinds[i]);
            i += 1;
        }
        out
    }

    /// Create a set containing all modifier kinds EXCEPT the ones listed.
    pub const fn all_except<const N: usize>(kinds: [ModifierKind; N]) -> Self {
        const ALL: ModifierKinds = ModifierKinds::new(ModifierKind::VARIANTS);
        Self(Self::new(kinds).0 ^ ALL.0)
    }

    pub const fn contains(self, kind: ModifierKind) -> bool {
        self.0 & (1 << (kind as u8)) != 0
    }

    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Check if this set contains any kinds not present in `other`.
    const fn has_any_not_in(self, other: Self) -> bool {
        self.0 & !other.0 != 0
    }

    pub const fn with(self, kind: ModifierKind) -> Self {
        Self(self.0 | (1 << (kind as u8)))
    }

    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub const fn count(self) -> usize {
        self.0.count_ones() as usize
    }

    fn iter(self) -> impl Iterator<Item = ModifierKind> {
        ModifierKind::VARIANTS.into_iter().filter(move |&kind| self.contains(kind))
    }
}

impl Display for ModifierKinds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, kind) in self.iter().enumerate() {
            if i != 0 {
                f.write_str(", ")?;
            }
            write!(f, "`{}`", kind.as_str())?;
        }
        Ok(())
    }
}

impl<'a> Parser<'a> {
    /// Skip keyword modifiers and annotations starting at token `n`.
    pub(crate) fn modifier_list_end_from(&self, mut n: usize) -> usize {
        loop {
            if self.nth_kind(n).is_modifier_kind() {
                n += 1;
                continue;
            }
            match self.annotation_end_from(n) {
                Some(next) => n = next,
                None => return n,
            }
        }
    }

    /// Check for a type declaration after modifiers.
    /// Treat `sealed`/`non-sealed` as modifiers only before classes or interfaces.
    pub(crate) fn at_type_declaration_start_with_modifiers(&self) -> bool {
        let (n, saw_contextual) = self.type_modifier_list_end_from(0);
        self.is_type_declaration_start_at(n)
            && (!saw_contextual
                || matches!(self.nth_kind(n), TokenKind::Class | TokenKind::Interface))
    }

    fn type_modifier_list_end_from(&self, mut n: usize) -> (usize, bool) {
        let mut saw_contextual = false;
        loop {
            if self.nth_kind(n).is_modifier_kind() {
                n += 1;
                continue;
            }
            if self.nth_kind(n) == TokenKind::Sealed {
                saw_contextual = true;
                n += 1;
                continue;
            }
            if self.is_non_sealed_modifier_at(n) {
                saw_contextual = true;
                n += 3;
                continue;
            }
            match self.annotation_end_from(n) {
                Some(next) => n = next,
                None => return (n, saw_contextual),
            }
        }
    }

    pub(crate) fn modifiers(&mut self) -> Modifiers<'a> {
        self.parse_modifiers(ModifierContext::Declaration)
    }

    /// Parse the modifiers of a variable, which can only be `final` (JLS §14.4).
    pub(crate) fn variable_modifiers(&mut self) -> Vec<'a, Modifier<'a>> {
        let modifiers = self.modifiers();
        self.verify_modifiers(
            &modifiers,
            VARIABLE_KINDS,
            diagnostics::modifier_cannot_be_used_here,
        );
        modifiers.list
    }

    /// Parse the modifiers of a lambda or exception parameter (JLS §15.27.1, §14.20).
    pub(crate) fn parameter_modifiers(&mut self) -> Vec<'a, Modifier<'a>> {
        let modifiers = self.modifiers();
        self.verify_modifiers(
            &modifiers,
            VARIABLE_KINDS,
            diagnostics::cannot_appear_on_a_parameter,
        );
        modifiers.list
    }

    pub(crate) fn record_component_modifiers(&mut self) -> Vec<'a, Modifier<'a>> {
        self.parse_modifiers(ModifierContext::RecordComponent).list
    }

    pub(crate) fn enum_constant_modifiers(&mut self) -> Vec<'a, Modifier<'a>> {
        self.parse_modifiers(ModifierContext::EnumConstant).list
    }

    fn parse_modifiers(&mut self, context: ModifierContext) -> Modifiers<'a> {
        let mut list = Vec::new_in(self);
        let mut kinds = ModifierKinds::none();
        loop {
            if self.kind() == TokenKind::At
                && (matches!(context, ModifierContext::EnumConstant)
                    || self.nth_kind(1).is_identifier())
            {
                let annotation = self.annotation();
                list.push(Modifier::Annotation(self.alloc(annotation)));
                continue;
            }
            if matches!(context, ModifierContext::RecordComponent | ModifierContext::EnumConstant) {
                break;
            }
            let (span, kind) = if self.kind() == TokenKind::Sealed
                && self.at_type_declaration_start_with_modifiers()
            {
                (self.bump().span, ModifierKind::Sealed)
            } else if self.is_non_sealed_modifier_at(0)
                && self.at_type_declaration_start_with_modifiers()
            {
                let start = self.cur_start();
                self.bump();
                self.expect(TokenKind::Minus);
                self.expect(TokenKind::Sealed);
                (self.end_span(start), ModifierKind::NonSealed)
            } else {
                let Some(kind) = modifier_kind(self.kind()) else {
                    break;
                };
                (self.bump().span, kind)
            };
            let modifier = KeywordModifier::new(span, kind, self);
            self.check_modifier(kinds, modifier);
            kinds = kinds.with(kind);
            list.push(Modifier::Keyword(modifier));
        }
        Modifiers { kinds, list }
    }

    /// Check the modifier just parsed against the ones before it.
    #[inline]
    pub(crate) fn check_modifier(
        &mut self,
        existing_kinds: ModifierKinds,
        modifier: KeywordModifier,
    ) {
        if existing_kinds.intersects(ILLEGAL_PRECEDING_MODIFIERS[modifier.kind as usize]) {
            self.illegal_modifier_error(existing_kinds, modifier);
        }
    }

    #[cold]
    #[inline(never)]
    fn illegal_modifier_error(&mut self, existing_kinds: ModifierKinds, modifier: KeywordModifier) {
        let KeywordModifier { span, kind } = modifier;

        if ACCESS_KINDS.contains(kind) {
            if existing_kinds.intersects(ACCESS_KINDS) {
                self.record_error(diagnostics::access_modifier_already_seen(span));
                return;
            }
        } else if existing_kinds.contains(kind) {
            self.record_error(diagnostics::modifier_already_seen(kind, span));
            return;
        }

        let on_type = self.at_type_declaration_start_with_modifiers();
        let illegal_kind = ILLEGAL_PRECEDING_MODIFIERS[kind as usize]
            .intersection(existing_kinds)
            .iter()
            .find(|&illegal_kind| !(on_type && is_legal_on_type(illegal_kind, kind)));
        if let Some(illegal_kind) = illegal_kind {
            self.record_error(diagnostics::modifier_cannot_be_used_with_other_modifier(
                kind,
                illegal_kind,
                span,
            ));
        }
    }

    /// Report each modifier that is not in `allowed`.
    #[inline]
    pub(crate) fn verify_modifiers(
        &mut self,
        modifiers: &Modifiers<'a>,
        allowed: ModifierKinds,
        create_diagnostic: fn(ModifierKind, ModifierKinds, Span) -> ParserDiagnostic<'a>,
    ) {
        if modifiers.kinds.has_any_not_in(allowed) {
            self.disallowed_modifiers_error(modifiers, allowed, create_diagnostic);
        }
    }

    #[cold]
    #[inline(never)]
    fn disallowed_modifiers_error(
        &mut self,
        modifiers: &Modifiers<'a>,
        allowed: ModifierKinds,
        create_diagnostic: fn(ModifierKind, ModifierKinds, Span) -> ParserDiagnostic<'a>,
    ) {
        for modifier in &modifiers.list {
            if let Modifier::Keyword(modifier) = modifier
                && !allowed.contains(modifier.kind)
            {
                self.record_error(create_diagnostic(modifier.kind, allowed, modifier.span));
            }
        }
    }

    fn is_non_sealed_modifier_at(&self, n: usize) -> bool {
        self.nth_kind(n) == TokenKind::Non
            && self.nth_kind(n + 1) == TokenKind::Minus
            && self.nth_kind(n + 2) == TokenKind::Sealed
            && self.adjacent(n)
            && self.adjacent(n + 1)
    }
}

pub const ACCESS_KINDS: ModifierKinds =
    ModifierKinds::new([ModifierKind::Public, ModifierKind::Protected, ModifierKind::Private]);

/// The only modifier of a local variable or parameter (JLS §8.4.1, §14.4).
pub const VARIABLE_KINDS: ModifierKinds = ModifierKinds::new([ModifierKind::Final]);

/// Lookup table for which modifiers are illegal preceding another modifier,
/// indexed by the [`ModifierKind`] discriminant of the later modifier.
static ILLEGAL_PRECEDING_MODIFIERS: [ModifierKinds; ModifierKind::VARIANTS.len()] = {
    let mut illegal = [ModifierKinds::none(); ModifierKind::VARIANTS.len()];
    let mut i = 0;
    while i < illegal.len() {
        let kind = ModifierKind::VARIANTS[i];
        let illegal_kinds = illegal_preceding_modifiers(kind);
        assert!(illegal_kinds.contains(kind), "Same modifier twice is always illegal");
        illegal[kind as usize] = illegal_kinds;
        i += 1;
    }
    illegal
};

/// Get which modifiers are illegal to precede a modifier (JLS §8.1.1, §8.3.1, §8.4.3, §9.4).
const fn illegal_preceding_modifiers(kind: ModifierKind) -> ModifierKinds {
    use ModifierKind::{
        Abstract, Default, Final, Native, NonSealed, Private, Protected, Public, Sealed, Static,
        Strictfp, Synchronized, Transient, Transitive, Volatile,
    };
    match kind {
        Public | Protected => ACCESS_KINDS,
        Private => ACCESS_KINDS.with(Abstract).with(Default),
        Abstract => ModifierKinds::new([
            Abstract,
            Private,
            Default,
            Static,
            Final,
            Native,
            Strictfp,
            Synchronized,
        ]),
        Default => ModifierKinds::new([Default, Private, Abstract, Static]),
        Static => ModifierKinds::new([Static, Abstract, Default]),
        Final => ModifierKinds::new([Final, Abstract, Sealed, NonSealed, Volatile]),
        Native => ModifierKinds::new([Native, Abstract, Strictfp]),
        Sealed | NonSealed => ModifierKinds::new([Sealed, NonSealed, Final]),
        Strictfp => ModifierKinds::new([Strictfp, Abstract, Native]),
        Synchronized => ModifierKinds::new([Synchronized, Abstract]),
        Volatile => ModifierKinds::new([Volatile, Final]),
        Transient | Transitive => ModifierKinds::new([kind]),
    }
}

/// Whether two modifiers that no method may combine are legal on a type, as in
/// `private static abstract class`.
const fn is_legal_on_type(a: ModifierKind, b: ModifierKind) -> bool {
    use ModifierKind::{Abstract, Private, Static, Strictfp};
    matches!(
        (a, b),
        (Abstract, Private | Static | Strictfp) | (Private | Static | Strictfp, Abstract)
    )
}

/// Map keyword modifiers. `default` reaches here only for interface members.
fn modifier_kind(kind: TokenKind) -> Option<ModifierKind> {
    Some(match kind {
        TokenKind::Public => ModifierKind::Public,
        TokenKind::Protected => ModifierKind::Protected,
        TokenKind::Private => ModifierKind::Private,
        TokenKind::Abstract => ModifierKind::Abstract,
        TokenKind::Default => ModifierKind::Default,
        TokenKind::Static => ModifierKind::Static,
        TokenKind::Final => ModifierKind::Final,
        TokenKind::Native => ModifierKind::Native,
        TokenKind::Strictfp => ModifierKind::Strictfp,
        TokenKind::Synchronized => ModifierKind::Synchronized,
        TokenKind::Transient => ModifierKind::Transient,
        TokenKind::Volatile => ModifierKind::Volatile,
        _ => return None,
    })
}
