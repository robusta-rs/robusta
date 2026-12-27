// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_parser/src/modifiers.rs

use super::*;

#[derive(Clone, Copy)]
enum ModifierContext {
    Declaration,
    RecordComponent,
    EnumConstant,
}

/// A set of modifier kinds, stored as a bitfield.
#[derive(Clone, Copy)]
pub struct ModifierKinds(u16);

impl ModifierKinds {
    pub const fn none() -> Self {
        Self(0)
    }

    const fn new<const N: usize>(kinds: [ModifierKind; N]) -> Self {
        let mut out = Self::none();
        let mut i = 0;
        while i < N {
            out = out.with(kinds[i]);
            i += 1;
        }
        out
    }

    const fn contains(self, kind: ModifierKind) -> bool {
        self.0 & (1 << (kind as u8)) != 0
    }

    const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn with(self, kind: ModifierKind) -> Self {
        Self(self.0 | (1 << (kind as u8)))
    }

    const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    fn iter(self) -> impl Iterator<Item = ModifierKind> {
        MODIFIER_KINDS.into_iter().filter(move |&kind| self.contains(kind))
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

    pub(crate) fn modifiers(&mut self) -> Vec<'a, Modifier<'a>> {
        self.parse_modifiers(ModifierContext::Declaration)
    }

    pub(crate) fn record_component_modifiers(&mut self) -> Vec<'a, Modifier<'a>> {
        self.parse_modifiers(ModifierContext::RecordComponent)
    }

    pub(crate) fn enum_constant_modifiers(&mut self) -> Vec<'a, Modifier<'a>> {
        self.parse_modifiers(ModifierContext::EnumConstant)
    }

    fn parse_modifiers(&mut self, context: ModifierContext) -> Vec<'a, Modifier<'a>> {
        let mut modifiers = Vec::new_in(self);
        let mut kinds = ModifierKinds::none();
        loop {
            if self.kind() == TokenKind::At
                && (matches!(context, ModifierContext::EnumConstant)
                    || self.nth_kind(1).is_identifier())
            {
                let annotation = self.annotation();
                modifiers.push(Modifier::Annotation(self.alloc(annotation)));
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
                self.expect(TokenKind::Minus, "`-` in `non-sealed`");
                self.expect(TokenKind::Sealed, "`sealed` in `non-sealed`");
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
            modifiers.push(Modifier::Keyword(modifier));
        }
        modifiers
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

    fn is_non_sealed_modifier_at(&self, n: usize) -> bool {
        self.nth_kind(n) == TokenKind::Non
            && self.nth_kind(n + 1) == TokenKind::Minus
            && self.nth_kind(n + 2) == TokenKind::Sealed
            && self.adjacent(n)
            && self.adjacent(n + 1)
    }
}

const ACCESS_KINDS: ModifierKinds =
    ModifierKinds::new([ModifierKind::Public, ModifierKind::Protected, ModifierKind::Private]);

/// Every modifier kind, in discriminant order.
const MODIFIER_KINDS: [ModifierKind; 15] = [
    ModifierKind::Public,
    ModifierKind::Protected,
    ModifierKind::Private,
    ModifierKind::Abstract,
    ModifierKind::Default,
    ModifierKind::Static,
    ModifierKind::Final,
    ModifierKind::Native,
    ModifierKind::Sealed,
    ModifierKind::NonSealed,
    ModifierKind::Strictfp,
    ModifierKind::Synchronized,
    ModifierKind::Transient,
    ModifierKind::Volatile,
    ModifierKind::Transitive,
];

/// Lookup table for which modifiers are illegal preceding another modifier,
/// indexed by the [`ModifierKind`] discriminant of the later modifier.
static ILLEGAL_PRECEDING_MODIFIERS: [ModifierKinds; MODIFIER_KINDS.len()] = {
    let mut illegal = [ModifierKinds::none(); MODIFIER_KINDS.len()];
    let mut i = 0;
    while i < illegal.len() {
        let kind = MODIFIER_KINDS[i];
        assert!(kind as usize == i, "`MODIFIER_KINDS` is in discriminant order");
        let illegal_kinds = illegal_preceding_modifiers(kind);
        assert!(illegal_kinds.contains(kind), "Same modifier twice is always illegal");
        illegal[i] = illegal_kinds;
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
