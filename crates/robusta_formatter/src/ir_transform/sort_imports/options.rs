use crate::options::is_identifier;

/// Configured order of the import section.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportOrder {
    pub sections: Vec<ImportSection>,
    pub groups: Vec<ImportGroup>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ImportSection {
    Static,
    Module,
    Type,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportGroup {
    pub matchers: Vec<ImportMatcher>,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum ImportMatcher {
    Prefix(String),
    All,
}

impl ImportOrder {
    /// Build the order from the listed `sections` and `groups`, where `None` keeps the default.
    ///
    /// Unlisted sections and a missing `*` group follow the listed ones.
    ///
    /// # Errors
    ///
    /// Returns an error if a section or matcher is duplicated, a matcher is malformed, or a group
    /// is empty.
    pub fn new<'n>(
        sections: Option<Vec<ImportSection>>,
        groups: Option<impl IntoIterator<Item = &'n [String]>>,
    ) -> Result<Self, String> {
        let default = Self::default();
        let sections = match sections {
            Some(sections) => complete_sections(sections, &default.sections)?,
            None => default.sections,
        };
        let groups = match groups {
            Some(groups) => parse_groups(groups)?,
            None => default.groups,
        };
        Ok(Self { sections, groups })
    }
}

fn complete_sections(
    mut sections: Vec<ImportSection>,
    default: &[ImportSection],
) -> Result<Vec<ImportSection>, String> {
    for (index, section) in sections.iter().enumerate() {
        if sections[..index].contains(section) {
            return Err(format!(
                "invalid format.import-order.sections: {} is duplicated",
                section.name()
            ));
        }
    }
    for section in default {
        if !sections.contains(section) {
            sections.push(*section);
        }
    }
    Ok(sections)
}

fn parse_groups<'n>(
    groups: impl IntoIterator<Item = &'n [String]>,
) -> Result<Vec<ImportGroup>, String> {
    let mut parsed_groups = Vec::new();
    let mut seen = Vec::new();
    for names in groups {
        if names.is_empty() {
            return Err("import group must not be empty".to_string());
        }

        let mut matchers = Vec::new();
        for name in names {
            let matcher = ImportMatcher::parse(name)?;
            if seen.contains(&matcher) {
                return Err(format!("import group {name:?} is duplicated"));
            }

            seen.push(matcher.clone());
            matchers.push(matcher);
        }
        parsed_groups.push(ImportGroup { matchers });
    }

    if !seen.contains(&ImportMatcher::All) {
        parsed_groups.push(ImportGroup { matchers: vec![ImportMatcher::All] });
    }
    Ok(parsed_groups)
}

impl ImportSection {
    const fn name(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Module => "module",
            Self::Type => "type",
        }
    }
}

impl ImportMatcher {
    fn parse(name: &str) -> Result<Self, String> {
        if name == "*" {
            return Ok(Self::All);
        }

        if !name.split('.').all(is_identifier) {
            return Err(format!("import group {name:?} is not a dotted package prefix or `*`"));
        }

        Ok(Self::Prefix(name.to_string()))
    }
}

impl Default for ImportOrder {
    fn default() -> Self {
        Self {
            sections: vec![ImportSection::Module, ImportSection::Type, ImportSection::Static],
            groups: vec![
                ImportGroup {
                    matchers: vec![
                        ImportMatcher::Prefix("java".to_string()),
                        ImportMatcher::Prefix("javax".to_string()),
                    ],
                },
                ImportGroup { matchers: vec![ImportMatcher::All] },
            ],
        }
    }
}
