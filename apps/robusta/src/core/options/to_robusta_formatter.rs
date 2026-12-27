use robusta_formatter::{
    AfterClosingBrace, CommentLineStrategy, DescriptionWithDot, ImportGroup, ImportMatcher,
    ImportOrder, ImportSection, IndentStyle, JavadocOptions, LineEnding, LineWrappingStyle,
    Options, SeparateTagGroups,
};

use super::super::format_config::{
    AfterClosingBraceConfig, CommentLineStrategyConfig, DescriptionWithDotConfig, FormatConfig,
    ImportGroupConfig, ImportOrderConfig, ImportSectionConfig, IndentStyleConfig, JavadocConfig,
    LineEndingConfig, LineWrappingStyleConfig, SeparateTagGroupsConfig,
};
use super::ValidatedOptions;
use super::validate::is_identifier;

/// Convert `FormatConfig` into `Options` for `robusta_formatter`.
///
/// `validated` holds the gate's results, so this cannot fail.
pub fn to_robusta_formatter(config: &FormatConfig, validated: ValidatedOptions) -> Options {
    let ValidatedOptions { line_width, indent_width, chain_break_after, import_order } = validated;
    let mut options = Options::default();

    if let Some(width) = line_width {
        options.line_width = width;
    }
    if let Some(style) = config.indent_style {
        options.indent_style = match style {
            IndentStyleConfig::Space => IndentStyle::Space,
            IndentStyleConfig::Tab => IndentStyle::Tab,
        };
    }
    if let Some(width) = indent_width {
        options.indent_width = width;
    }
    if let Some(placement) = config.after_closing_brace {
        options.after_closing_brace = match placement {
            AfterClosingBraceConfig::SameLine => AfterClosingBrace::SameLine,
            AfterClosingBraceConfig::NewLine => AfterClosingBrace::NewLine,
        };
    }
    if let Some(names) = chain_break_after {
        options.chain_break_after = names;
    }
    if let Some(import_order) = import_order {
        options.import_order = import_order;
    }
    if let Some(javadoc) = &config.javadoc {
        options.javadoc = to_javadoc(javadoc);
    }
    if let Some(text_blocks) = config.text_blocks {
        options.text_blocks = text_blocks;
    }
    if let Some(ending) = config.line_ending {
        options.line_ending = match ending {
            LineEndingConfig::Lf => LineEnding::Lf,
            LineEndingConfig::Crlf => LineEnding::Crlf,
            LineEndingConfig::Cr => LineEnding::Cr,
        };
    }
    if let Some(insert) = config.insert_final_newline {
        options.insert_final_newline = insert;
    }

    options
}

fn to_javadoc(config: &JavadocConfig) -> Option<JavadocOptions> {
    let settings = match config {
        JavadocConfig::Enabled(enabled) => return enabled.then(JavadocOptions::default),
        JavadocConfig::Settings(settings) => settings,
    };

    let mut options = JavadocOptions::default();
    if let Some(capitalize) = settings.capitalize_descriptions {
        options.capitalize_descriptions = capitalize;
    }
    if let Some(dot) = settings.description_with_dot {
        options.description_with_dot = match dot {
            DescriptionWithDotConfig::Never => DescriptionWithDot::Never,
            DescriptionWithDotConfig::Summary => DescriptionWithDot::Summary,
            DescriptionWithDotConfig::Always => DescriptionWithDot::Always,
        };
    }
    if let Some(strategy) = settings.comment_line_strategy {
        options.comment_line_strategy = match strategy {
            CommentLineStrategyConfig::SingleLine => CommentLineStrategy::SingleLine,
            CommentLineStrategyConfig::Multiline => CommentLineStrategy::Multiline,
            CommentLineStrategyConfig::Keep => CommentLineStrategy::Keep,
        };
    }
    if let Some(style) = settings.line_wrapping_style {
        options.line_wrapping_style = match style {
            LineWrappingStyleConfig::Greedy => LineWrappingStyle::Greedy,
            LineWrappingStyleConfig::Keep => LineWrappingStyle::Keep,
        };
    }
    if let Some(policy) = settings.separate_tag_groups {
        options.separate_tag_groups = match policy {
            SeparateTagGroupsConfig::Never => SeparateTagGroups::Never,
            SeparateTagGroupsConfig::BeforeReturn => SeparateTagGroups::BeforeReturn,
            SeparateTagGroupsConfig::Always => SeparateTagGroups::Always,
        };
    }
    if let Some(tags) = settings.paragraph_html_tags {
        options.paragraph_html_tags = tags;
    }

    Some(options)
}

/// Derive the [`ImportOrder`] for the gate ([`super::validate()`]).
///
/// # Errors
///
/// Returns an error if a section or matcher is duplicated or a matcher is malformed.
pub(super) fn to_import_order(config: &FormatConfig) -> Result<Option<ImportOrder>, String> {
    let Some(ImportOrderConfig { sections, groups }) = &config.import_order else {
        return Ok(None);
    };
    let sections = to_import_sections(sections.as_deref())?;
    let Some(groups) = groups else {
        return Ok(Some(ImportOrder { sections, ..ImportOrder::default() }));
    };
    let mut parsed_groups = Vec::new();
    let mut seen = Vec::new();
    for group in groups {
        let raw_matchers = import_group_matchers(group);
        if raw_matchers.is_empty() {
            return Err("import group must not be empty".to_string());
        }

        let mut matchers = Vec::new();
        for raw in raw_matchers {
            let matcher = parse_import_matcher(raw)?;
            if seen.contains(&matcher) {
                return Err(format!("import group {raw:?} is duplicated"));
            }

            seen.push(matcher.clone());
            matchers.push(matcher);
        }
        parsed_groups.push(ImportGroup { matchers });
    }

    if !seen.contains(&ImportMatcher::All) {
        parsed_groups.push(ImportGroup { matchers: vec![ImportMatcher::All] });
    }

    Ok(Some(ImportOrder { sections, groups: parsed_groups }))
}

fn to_import_sections(
    config: Option<&[ImportSectionConfig]>,
) -> Result<Vec<ImportSection>, String> {
    let Some(config) = config else {
        return Ok(ImportOrder::default().sections);
    };
    let mut sections = Vec::new();
    for section in config {
        let section = match section {
            ImportSectionConfig::Static => ImportSection::Static,
            ImportSectionConfig::Module => ImportSection::Module,
            ImportSectionConfig::Type => ImportSection::Type,
        };
        if sections.contains(&section) {
            return Err(format!(
                "invalid format.import-order.sections: {} is duplicated",
                import_section_name(section)
            ));
        }
        sections.push(section);
    }
    for section in ImportOrder::default().sections {
        if !sections.contains(&section) {
            sections.push(section);
        }
    }
    Ok(sections)
}

const fn import_section_name(section: ImportSection) -> &'static str {
    match section {
        ImportSection::Static => "static",
        ImportSection::Module => "module",
        ImportSection::Type => "type",
    }
}

fn import_group_matchers(config: &ImportGroupConfig) -> &[String] {
    match config {
        ImportGroupConfig::Single(matcher) => std::slice::from_ref(matcher),
        ImportGroupConfig::Inline(matchers) => matchers,
    }
}

fn parse_import_matcher(raw: &str) -> Result<ImportMatcher, String> {
    if raw == "*" {
        return Ok(ImportMatcher::All);
    }

    if !raw.split('.').all(is_identifier) {
        return Err(format!("import group {raw:?} is not a dotted package prefix or `*`"));
    }

    Ok(ImportMatcher::Prefix(raw.to_string()))
}

#[cfg(test)]
mod tests {
    use robusta_formatter::{
        AfterClosingBrace, CommentLineStrategy, DescriptionWithDot, ImportGroup, ImportMatcher,
        ImportOrder,
        ImportSection::{Module, Static, Type},
        IndentStyle, JavadocOptions, LineEnding, LineWrappingStyle, Options, SeparateTagGroups,
    };
    use serde_json::json;

    use super::super::validate::validate;
    use super::{FormatConfig, to_robusta_formatter};

    fn format_config(json: serde_json::Value) -> FormatConfig {
        serde_json::from_value(json).unwrap()
    }

    /// Validate `config`, then build its options, as loading a configuration does.
    fn build(config: &FormatConfig) -> Result<Options, String> {
        Ok(to_robusta_formatter(config, validate(config)?))
    }

    fn prefixes(names: &[&str]) -> ImportGroup {
        ImportGroup {
            matchers: names.iter().map(|name| ImportMatcher::Prefix((*name).to_string())).collect(),
        }
    }

    fn catch_all() -> ImportGroup {
        ImportGroup { matchers: vec![ImportMatcher::All] }
    }

    #[test]
    fn widths_accept_exactly_their_ranges() {
        for (line_width, indent_width) in [(1, 0), (320, 24)] {
            let config =
                format_config(json!({ "line-width": line_width, "indent-width": indent_width }));
            let options = build(&config).unwrap();
            assert_eq!(options.line_width.value(), line_width);
            assert_eq!(options.indent_width.value(), indent_width);
        }

        for (key, value, range) in [
            ("line-width", 0, "1 and 320"),
            ("line-width", 321, "1 and 320"),
            ("indent-width", 25, "0 and 24"),
        ] {
            assert_eq!(
                build(&format_config(json!({ key: value }))).unwrap_err(),
                format!("invalid format.{key}: must be between {range}; got {value}")
            );
        }
    }

    #[test]
    fn indent_style_defaults_to_space_and_final_newline_to_true() {
        for (config, indent_style, insert_final_newline) in [
            (json!({}), IndentStyle::Space, true),
            (json!({ "indent-style": "space" }), IndentStyle::Space, true),
            (
                json!({ "indent-style": "tab", "insert-final-newline": false }),
                IndentStyle::Tab,
                false,
            ),
        ] {
            let options = build(&format_config(config)).unwrap();
            assert_eq!(options.indent_style, indent_style);
            assert_eq!(options.insert_final_newline, insert_final_newline);
        }
    }

    #[test]
    fn javadoc_defaults_to_disabled_and_takes_settings() {
        for (config, expected) in [
            (json!({}), None),
            (json!({ "javadoc": false }), None),
            (json!({ "javadoc": true }), Some(JavadocOptions::default())),
            (
                json!({
                    "javadoc": { "comment-line-strategy": "keep", "separate-tag-groups": "always" }
                }),
                Some(JavadocOptions {
                    comment_line_strategy: CommentLineStrategy::Keep,
                    separate_tag_groups: SeparateTagGroups::Always,
                    ..JavadocOptions::default()
                }),
            ),
            (
                json!({
                    "javadoc": {
                        "capitalize-descriptions": true,
                        "description-with-dot": "always",
                        "comment-line-strategy": "multiline",
                        "line-wrapping-style": "keep",
                        "separate-tag-groups": "before-return",
                        "paragraph-html-tags": true,
                    }
                }),
                Some(JavadocOptions {
                    capitalize_descriptions: true,
                    description_with_dot: DescriptionWithDot::Always,
                    comment_line_strategy: CommentLineStrategy::Multiline,
                    line_wrapping_style: LineWrappingStyle::Keep,
                    separate_tag_groups: SeparateTagGroups::BeforeReturn,
                    paragraph_html_tags: true,
                }),
            ),
        ] {
            assert_eq!(build(&format_config(config)).unwrap().javadoc, expected);
        }
    }

    #[test]
    fn after_closing_brace_defaults_to_same_line() {
        for (config, expected) in [
            (json!({}), AfterClosingBrace::SameLine),
            (json!({ "after-closing-brace": null }), AfterClosingBrace::SameLine),
            (json!({ "after-closing-brace": "same-line" }), AfterClosingBrace::SameLine),
            (json!({ "after-closing-brace": "new-line" }), AfterClosingBrace::NewLine),
        ] {
            assert_eq!(build(&format_config(config)).unwrap().after_closing_brace, expected);
        }
    }

    #[test]
    fn text_blocks_defaults_to_false() {
        for (config, expected) in [
            (json!({}), false),
            (json!({ "text-blocks": null }), false),
            (json!({ "text-blocks": false }), false),
            (json!({ "text-blocks": true }), true),
        ] {
            assert_eq!(build(&format_config(config)).unwrap().text_blocks, expected);
        }
    }

    #[test]
    fn line_ending_defaults_to_lf() {
        for (config, expected) in [
            (json!({}), LineEnding::Lf),
            (json!({ "line-ending": "lf" }), LineEnding::Lf),
            (json!({ "line-ending": "crlf" }), LineEnding::Crlf),
            (json!({ "line-ending": "cr" }), LineEnding::Cr),
        ] {
            assert_eq!(build(&format_config(config)).unwrap().line_ending, expected);
        }
    }

    #[test]
    fn chain_break_after_rejects_names_no_method_has() {
        let defaults = ["stream", "parallelStream"];
        let names = ["*", "to*", "*1", "record", "$", "_"];
        for (config, expected) in [
            (json!({}), &defaults[..]),
            (json!({ "chain-break-after": null }), &defaults),
            (json!({ "chain-break-after": [] }), &[]),
            (json!({ "chain-break-after": names }), &names),
        ] {
            assert_eq!(build(&format_config(config)).unwrap().chain_break_after, expected);
        }

        for name in ["", "stream()", "str?am", "1*", "class", "true"] {
            assert_eq!(
                build(&format_config(json!({ "chain-break-after": [name] }))).unwrap_err(),
                format!("invalid format.chain-break-after: {name:?} matches no method name")
            );
        }
    }

    #[test]
    fn import_order_reads_groups_and_sections() {
        for (import_order, expected) in [
            (
                json!({ "groups": [["java", "javax"], "org"] }),
                ImportOrder {
                    groups: vec![prefixes(&["java", "javax"]), prefixes(&["org"]), catch_all()],
                    ..ImportOrder::default()
                },
            ),
            (
                json!({
                    "groups": [
                        ["java", "javax"],
                        "*",
                        ["com.example.platform", "com.example.billing"],
                    ],
                    "sections": ["static", "type", "module"],
                }),
                ImportOrder {
                    groups: vec![
                        prefixes(&["java", "javax"]),
                        catch_all(),
                        prefixes(&["com.example.platform", "com.example.billing"]),
                    ],
                    sections: vec![Static, Type, Module],
                },
            ),
            (
                json!({ "groups": [] }),
                ImportOrder { groups: vec![catch_all()], ..ImportOrder::default() },
            ),
        ] {
            let config = format_config(json!({ "import-order": import_order }));
            assert_eq!(build(&config).unwrap().import_order, expected);
        }
    }

    #[test]
    fn unlisted_import_sections_follow_in_default_order() {
        for (sections, expected) in [
            (json!(["static"]), [Static, Module, Type]),
            (json!(["static", "module"]), [Static, Module, Type]),
            (json!([]), [Module, Type, Static]),
            (json!(["type"]), [Type, Module, Static]),
            (json!(["module"]), [Module, Type, Static]),
        ] {
            let config = format_config(json!({ "import-order": { "sections": sections } }));
            assert_eq!(build(&config).unwrap().import_order.sections, expected, "{config:?}");
        }
    }

    #[test]
    fn import_groups_accept_contextual_keywords_and_non_ascii_names() {
        for name in ["com.record", "com.module.x", "com.sealed", "com.é"] {
            let config = format_config(json!({ "import-order": { "groups": [name] } }));
            assert_eq!(build(&config).unwrap().import_order.groups[0], prefixes(&[name]));
        }
    }

    #[test]
    fn import_groups_accept_overlapping_prefixes_and_the_catch_all_anywhere() {
        for (groups, expected) in [
            (json!(["*", "com.example"]), vec![catch_all(), prefixes(&["com.example"])]),
            (
                json!(["com", "com.example"]),
                vec![prefixes(&["com"]), prefixes(&["com.example"]), catch_all()],
            ),
            (
                json!(["com.example", "*", "com"]),
                vec![prefixes(&["com.example"]), catch_all(), prefixes(&["com"])],
            ),
            (
                json!([["*", "com"], "com.example"]),
                vec![
                    ImportGroup {
                        matchers: vec![
                            ImportMatcher::All,
                            ImportMatcher::Prefix("com".to_string()),
                        ],
                    },
                    prefixes(&["com.example"]),
                ],
            ),
            // The names share only text, not a dotted prefix.
            (
                json!(["java", "javax"]),
                vec![prefixes(&["java"]), prefixes(&["javax"]), catch_all()],
            ),
        ] {
            let config = format_config(json!({ "import-order": { "groups": groups } }));
            assert_eq!(build(&config).unwrap().import_order.groups, expected);
        }
    }

    #[test]
    fn import_order_rejects_duplicates_and_empty_groups() {
        for (import_order, message) in [
            (
                json!({ "sections": ["static", "static"] }),
                "invalid format.import-order.sections: static is duplicated",
            ),
            (
                json!({ "groups": ["java", ["javax", "java"]] }),
                "import group \"java\" is duplicated",
            ),
            (json!({ "groups": [[]] }), "import group must not be empty"),
        ] {
            let config = format_config(json!({ "import-order": import_order }));
            assert_eq!(build(&config).unwrap_err(), message);
        }
    }

    #[test]
    fn import_groups_reject_names_no_import_has() {
        for group in [
            "",
            "<module>",
            "<static>",
            "java.**",
            "com/acme",
            "com.",
            "com..acme",
            "com. acme",
            "com.my-app",
            "com.a;",
            "1a",
            "com.class",
            "com.enum",
        ] {
            let config = format_config(json!({ "import-order": { "groups": [group] } }));
            assert_eq!(
                build(&config).unwrap_err(),
                format!("import group {group:?} is not a dotted package prefix or `*`")
            );
        }
    }
}
