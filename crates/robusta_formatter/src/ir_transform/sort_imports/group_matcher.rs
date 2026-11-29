use std::borrow::Cow;

use super::options::{ImportGroup, ImportMatcher, ImportOrder, ImportSection};
use robusta_ast::{ImportDeclaration, ImportKind};
use robusta_formatter_core::SourceText;
use robusta_span::GetSpan;

/// The section an import belongs to, matched against [`ImportSection`].
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum ImportKindKey {
    Module,
    Type,
    Static,
}

/// Sort by section, kind, group, entry, then name.
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct ImportSortKey<'a> {
    pub(crate) section: usize,
    kind: ImportKindKey,
    pub(crate) group: usize,
    entry: usize,
    imported: Cow<'a, str>,
}

pub fn import_sort_key<'a>(
    order: &ImportOrder,
    source_text: SourceText<'a>,
    import: &ImportDeclaration<'a>,
) -> ImportSortKey<'a> {
    let kind = match import.kind {
        ImportKind::SingleStatic | ImportKind::StaticOnDemand => ImportKindKey::Static,
        ImportKind::SingleModule => ImportKindKey::Module,
        ImportKind::SingleType | ImportKind::TypeOnDemand => ImportKindKey::Type,
    };
    let imported = imported_name(source_text, import);
    let (group, entry) = if kind == ImportKindKey::Module {
        (0, 0)
    } else {
        order
            .groups
            .iter()
            .enumerate()
            .filter_map(|(index, group)| {
                group.match_entry(&imported).map(|(entry, length)| (index, entry, length))
            })
            .max_by_key(|&(_, _, length)| length)
            .map_or((order.groups.len(), 0), |(group, entry, _)| (group, entry))
    };
    let section = order
        .sections
        .iter()
        .position(|section| section.matches(kind))
        .unwrap_or(order.sections.len());
    ImportSortKey { section, kind, group, entry, imported }
}

/// The dotted imported name, with `.*` after an on-demand import's.
///
/// Borrows the source when it writes the name with ASCII identifier characters
/// and dots alone, leaving no escape, ignorable character, comment or
/// whitespace for decoding to remove.
fn imported_name<'a>(source_text: SourceText<'a>, import: &ImportDeclaration<'a>) -> Cow<'a, str> {
    let on_demand = matches!(import.kind, ImportKind::TypeOnDemand | ImportKind::StaticOnDemand);
    let span = import.name.span();
    let written = source_text.slice_range(span.start, span.end);
    if written
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'$'))
    {
        debug_assert_eq!(written, import.name.dotted());
        if !on_demand {
            return Cow::Borrowed(written);
        }
        let with_wildcard = source_text.as_str().get(span.start as usize..span.end as usize + 2);
        if let Some(with_wildcard) = with_wildcard.filter(|text| text.ends_with(".*")) {
            return Cow::Borrowed(with_wildcard);
        }
    }
    let mut imported = import.name.dotted();
    if on_demand {
        imported.push_str(".*");
    }
    Cow::Owned(imported)
}

impl ImportGroup {
    fn match_entry(&self, imported: &str) -> Option<(usize, usize)> {
        self.matchers
            .iter()
            .enumerate()
            .filter(|(_, matcher)| matcher.matches_import(imported))
            .map(|(entry, matcher)| {
                let length = match matcher {
                    ImportMatcher::Prefix(prefix) => prefix.len(),
                    ImportMatcher::All => 0,
                };
                (entry, length)
            })
            .max_by_key(|&(_, length)| length)
    }
}

impl ImportMatcher {
    /// Whether this matcher selects one dotted imported name.
    ///
    /// Prefixes match only on package-segment boundaries: `java` matches
    /// `java.util.List`, but not `javax.inject.Inject`.
    pub fn matches_import(&self, imported: &str) -> bool {
        match self {
            Self::Prefix(prefix) => prefix_matches_import(prefix, imported),
            Self::All => true,
        }
    }
}

impl ImportSection {
    fn matches(self, kind: ImportKindKey) -> bool {
        matches!(
            (self, kind),
            (Self::Static, ImportKindKey::Static)
                | (Self::Module, ImportKindKey::Module)
                | (Self::Type, ImportKindKey::Type)
        )
    }
}

fn prefix_matches_import(prefix: &str, imported: &str) -> bool {
    imported == prefix || imported.strip_prefix(prefix).is_some_and(|tail| tail.starts_with('.'))
}
