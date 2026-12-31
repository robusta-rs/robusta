// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/napi/playground/src/options.rs

use napi::Either;
use napi_derive::napi;

#[napi(object)]
#[derive(Default)]
pub struct RobustaOptions {
    pub run: RobustaRunOptions,
    pub linter: Option<RobustaLinterOptions>,
    pub formatter: Option<RobustaFormatterOptions>,
}

#[napi(object)]
#[derive(Default, Clone, Copy)]
pub struct RobustaRunOptions {
    pub lint: bool,
    pub formatter: bool,
}

#[napi(object)]
#[derive(Default)]
pub struct RobustaLinterOptions {
    /// The `lint` section of `robusta.yaml`, as JSON
    pub config: Option<String>,
}

/// The settings of the `format` section of `robusta.yaml` that apply to a single file
#[napi(object)]
#[derive(Default)]
pub struct RobustaFormatterOptions {
    /// Maximum line width (default: 100)
    pub line_width: Option<u16>,
    /// Character style of the indentation (default: "space")
    #[napi(ts_type = "'space' | 'tab' | undefined")]
    pub indent_style: Option<String>,
    /// Display columns per indentation level (default: 2)
    pub indent_width: Option<u8>,
    /// Where `else`, `catch`, and `finally` go after a closing brace (default: "same-line")
    #[napi(ts_type = "'same-line' | 'new-line' | undefined")]
    pub after_closing_brace: Option<String>,
    /// Method names whose first call ends a broken chain's first line
    /// (default: `["stream", "parallelStream"]`)
    pub chain_break_after: Option<Vec<String>>,
    /// Order of the imports
    pub import_order: Option<RobustaImportOrderOptions>,
    /// Format Javadoc comments, with the default settings for `true` (default: false)
    pub javadoc: Option<Either<bool, RobustaJavadocOptions>>,
    /// Place the `"""` of a text block as Google Java Style does (default: false)
    pub text_blocks: Option<bool>,
    /// Line ending type (default: "lf")
    #[napi(ts_type = "'lf' | 'crlf' | 'cr' | undefined")]
    pub line_ending: Option<String>,
    /// End non-empty output with one line ending (default: true)
    pub insert_final_newline: Option<bool>,
}

#[napi(object)]
#[derive(Default)]
pub struct RobustaImportOrderOptions {
    /// Import kinds in section order (default: `["module", "type", "static"]`)
    #[napi(ts_type = "Array<'static' | 'module' | 'type'> | undefined")]
    pub sections: Option<Vec<String>>,
    /// Groups of package prefixes, where `*` matches every other import
    /// (default: `[["java", "javax"], "*"]`)
    pub groups: Option<Vec<Either<String, Vec<String>>>>,
}

#[napi(object)]
#[derive(Default)]
pub struct RobustaJavadocOptions {
    /// Capitalize the first word of each description paragraph and Markdown list item
    /// (default: false)
    pub capitalize_descriptions: Option<bool>,
    /// Which descriptions that end in a letter or digit get a period (default: "never")
    #[napi(ts_type = "'never' | 'summary' | 'always' | undefined")]
    pub description_with_dot: Option<String>,
    /// When a traditional comment uses the single-line form (default: "single-line")
    #[napi(ts_type = "'single-line' | 'multiline' | 'keep' | undefined")]
    pub comment_line_strategy: Option<String>,
    /// Whether paragraphs are rewrapped or keep line breaks that fit (default: "greedy")
    #[napi(ts_type = "'greedy' | 'keep' | undefined")]
    pub line_wrapping_style: Option<String>,
    /// Where blank lines separate block tags (default: "never")
    #[napi(ts_type = "'never' | 'before-return' | 'always' | undefined")]
    pub separate_tag_groups: Option<String>,
    /// Start each paragraph after the first of a traditional comment with `<p>` (default: false)
    pub paragraph_html_tags: Option<bool>,
}
