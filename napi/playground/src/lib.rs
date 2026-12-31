// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/napi/playground/src/lib.rs

use std::path::Path;

use napi::Either;
use napi_derive::napi;

use robusta_allocator::Allocator;
use robusta_ast::CompilationUnit;
use robusta_diagnostics::RobustaDiagnostic;
use robusta_formatter::{
    AfterClosingBrace, CommentLineStrategy, DescriptionWithDot, ImportOrder, ImportSection,
    IndentStyle, IndentWidth, JavadocOptions, LineEnding, LineWidth, LineWrappingStyle, Options,
    SeparateTagGroups, format_compilation_unit, validate_chain_break_after,
};
use robusta_linter::{ConfigStoreBuilder, LintConfigFile, LintOptions};
use robusta_napi::RobustaError;
use robusta_parser::Source;
use robusta_semantic::SemanticBuilder;

mod options;
pub use options::*;

#[derive(Default)]
#[napi]
pub struct Robusta {
    /// The formatted source, or an empty string if the source has a syntax error.
    pub formatted_text: String,
    diagnostics: Vec<RobustaDiagnostic>,
    source_text: String,
}

#[napi]
impl Robusta {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    #[napi]
    pub fn get_diagnostics(&self) -> Vec<RobustaError> {
        RobustaError::from_diagnostics("", &self.source_text, self.diagnostics.clone())
    }

    /// # Errors
    /// Invalid linter or formatter options
    #[napi]
    #[allow(clippy::allow_attributes, clippy::needless_pass_by_value)]
    pub fn run(&mut self, source_text: String, options: RobustaOptions) -> napi::Result<()> {
        self.source_text.clone_from(&source_text);
        self.diagnostics = vec![];
        self.formatted_text = String::new();

        let RobustaOptions { run: run_options, linter, formatter } = options;

        let allocator = Allocator::default();
        let ret = Source::from_str(&source_text, &allocator).parse();
        if !ret.diagnostics.is_empty() {
            self.diagnostics = ret.diagnostics;
            return Ok(());
        }

        if run_options.lint {
            self.run_linter(&ret.unit, &linter.unwrap_or_default())?;
        }

        if run_options.formatter {
            let format_options = Self::convert_formatter_options(&formatter.unwrap_or_default())?;
            self.formatted_text = format_compilation_unit(&allocator, &ret.unit, &format_options);
        }

        Ok(())
    }

    fn run_linter(
        &mut self,
        unit: &CompilationUnit<'_>,
        linter_options: &RobustaLinterOptions,
    ) -> napi::Result<()> {
        let config = match &linter_options.config {
            Some(config) => serde_json::from_str(config).map_err(invalid_options)?,
            None => LintConfigFile::default(),
        };
        let config_builder = ConfigStoreBuilder::from_config(config).map_err(invalid_options)?;

        let semantic_ret = SemanticBuilder::new().build(unit);
        if !semantic_ret.diagnostics.is_empty() {
            self.diagnostics.extend(semantic_ret.diagnostics);
            return Ok(());
        }

        let lint_options = LintOptions {
            report_unused_suppressions: config_builder.options().report_unused_suppressions,
            ..LintOptions::default()
        };
        let linter = config_builder.build(Path::new("")).apply_overrides(Path::new("Test.java"));
        let diagnostics = linter.lint_with_options(&semantic_ret.semantic, lint_options);
        self.diagnostics.extend(diagnostics.into_iter().map(RobustaDiagnostic::from));
        Ok(())
    }

    fn convert_formatter_options(options: &RobustaFormatterOptions) -> napi::Result<Options> {
        let mut format_options = Options::default();

        if let Some(line_width) = options.line_width {
            format_options.line_width = LineWidth::try_from(line_width).map_err(invalid_options)?;
        }

        format_options.indent_style = match options.indent_style.as_deref() {
            Some("space") => IndentStyle::Space,
            Some("tab") => IndentStyle::Tab,
            Some(value) => return Err(unknown_value("indentStyle", value)),
            None => format_options.indent_style,
        };

        if let Some(indent_width) = options.indent_width {
            format_options.indent_width =
                IndentWidth::try_from(indent_width).map_err(invalid_options)?;
        }

        format_options.after_closing_brace = match options.after_closing_brace.as_deref() {
            Some("same-line") => AfterClosingBrace::SameLine,
            Some("new-line") => AfterClosingBrace::NewLine,
            Some(value) => return Err(unknown_value("afterClosingBrace", value)),
            None => format_options.after_closing_brace,
        };

        if let Some(names) = &options.chain_break_after {
            validate_chain_break_after(names).map_err(invalid_options)?;
            format_options.chain_break_after.clone_from(names);
        }

        if let Some(import_order) = &options.import_order {
            format_options.import_order = Self::convert_import_order(import_order)?;
        }

        format_options.javadoc = match &options.javadoc {
            Some(Either::A(enabled)) => enabled.then(JavadocOptions::default),
            Some(Either::B(javadoc)) => Some(Self::convert_javadoc_options(javadoc)?),
            None => format_options.javadoc,
        };

        if let Some(text_blocks) = options.text_blocks {
            format_options.text_blocks = text_blocks;
        }

        format_options.line_ending = match options.line_ending.as_deref() {
            Some("lf") => LineEnding::Lf,
            Some("crlf") => LineEnding::Crlf,
            Some("cr") => LineEnding::Cr,
            Some(value) => return Err(unknown_value("lineEnding", value)),
            None => format_options.line_ending,
        };

        if let Some(insert_final_newline) = options.insert_final_newline {
            format_options.insert_final_newline = insert_final_newline;
        }

        Ok(format_options)
    }

    fn convert_import_order(options: &RobustaImportOrderOptions) -> napi::Result<ImportOrder> {
        let sections = options
            .sections
            .as_ref()
            .map(|sections| {
                sections
                    .iter()
                    .map(|section| match section.as_str() {
                        "static" => Ok(ImportSection::Static),
                        "module" => Ok(ImportSection::Module),
                        "type" => Ok(ImportSection::Type),
                        value => Err(unknown_value("importOrder.sections", value)),
                    })
                    .collect::<napi::Result<Vec<_>>>()
            })
            .transpose()?;
        let groups = options.groups.as_ref().map(|groups| {
            groups.iter().map(|group| match group {
                Either::A(name) => std::slice::from_ref(name),
                Either::B(names) => names,
            })
        });
        ImportOrder::new(sections, groups).map_err(invalid_options)
    }

    fn convert_javadoc_options(options: &RobustaJavadocOptions) -> napi::Result<JavadocOptions> {
        let mut javadoc_options = JavadocOptions::default();

        if let Some(capitalize_descriptions) = options.capitalize_descriptions {
            javadoc_options.capitalize_descriptions = capitalize_descriptions;
        }

        javadoc_options.description_with_dot = match options.description_with_dot.as_deref() {
            Some("never") => DescriptionWithDot::Never,
            Some("summary") => DescriptionWithDot::Summary,
            Some("always") => DescriptionWithDot::Always,
            Some(value) => return Err(unknown_value("javadoc.descriptionWithDot", value)),
            None => javadoc_options.description_with_dot,
        };

        javadoc_options.comment_line_strategy = match options.comment_line_strategy.as_deref() {
            Some("single-line") => CommentLineStrategy::SingleLine,
            Some("multiline") => CommentLineStrategy::Multiline,
            Some("keep") => CommentLineStrategy::Keep,
            Some(value) => return Err(unknown_value("javadoc.commentLineStrategy", value)),
            None => javadoc_options.comment_line_strategy,
        };

        javadoc_options.line_wrapping_style = match options.line_wrapping_style.as_deref() {
            Some("greedy") => LineWrappingStyle::Greedy,
            Some("keep") => LineWrappingStyle::Keep,
            Some(value) => return Err(unknown_value("javadoc.lineWrappingStyle", value)),
            None => javadoc_options.line_wrapping_style,
        };

        javadoc_options.separate_tag_groups = match options.separate_tag_groups.as_deref() {
            Some("never") => SeparateTagGroups::Never,
            Some("before-return") => SeparateTagGroups::BeforeReturn,
            Some("always") => SeparateTagGroups::Always,
            Some(value) => return Err(unknown_value("javadoc.separateTagGroups", value)),
            None => javadoc_options.separate_tag_groups,
        };

        if let Some(paragraph_html_tags) = options.paragraph_html_tags {
            javadoc_options.paragraph_html_tags = paragraph_html_tags;
        }

        Ok(javadoc_options)
    }
}

#[expect(clippy::needless_pass_by_value)]
fn invalid_options(error: impl ToString) -> napi::Error {
    napi::Error::from_reason(error.to_string())
}

fn unknown_value(option: &str, value: &str) -> napi::Error {
    invalid_options(format!("unknown value `{value}` for `{option}`"))
}
