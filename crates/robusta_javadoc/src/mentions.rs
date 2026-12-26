use robusta_syntax::identifier::identifier_name;

use crate::{Structure, Tag};

impl Structure<'_> {
    /// Whether the document mentions `name` as a tag subject or a whole name in
    /// its content. The content fallback deliberately remains conservative:
    /// keeping an import is safer than deleting one referenced only in prose.
    pub fn mentions(&self, name: &str) -> bool {
        let name = identifier_name(name);
        let contains = |text: &str| contains_name(&identifier_name(text), &name);
        self.tags().iter().filter_map(Tag::referenced_name).any(contains)
            || contains(self.content())
    }
}

fn contains_name(haystack: &str, name: &str) -> bool {
    !name.is_empty()
        && haystack.match_indices(name).any(|(start, matched)| {
            let before = haystack[..start].chars().next_back();
            let after = haystack[start + matched.len()..].chars().next();
            before.is_none_or(|character| !identifier_character(character))
                && after.is_none_or(|character| !identifier_character(character))
        })
}

fn identifier_character(character: char) -> bool {
    character.is_alphanumeric()
        || character == '_'
        || character == '$'
        || (!character.is_ascii()
            && !character.is_whitespace()
            && !character.is_ascii_punctuation())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_boundaries_conservatively_include_unicode_identifier_parts() {
        assert!(!contains_name("A\u{301}", "A"));
        assert!(!contains_name("$List", "List"));
        assert!(contains_name("See List.", "List"));
    }
}
