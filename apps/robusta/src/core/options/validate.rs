use std::path::Path;

use cow_utils::CowUtils;
use robusta_formatter::{ImportOrder, IndentWidth, LineWidth};
use robusta_lexer::TokenKind;
use robusta_syntax::identifier::{IdentifierPart, identifier_part, is_identifier_start};

use super::super::format_config::FormatConfig;
use super::to_robusta_formatter::to_import_order;
use crate::config_loader::ConfigError;

/// Every value whose derivation can fail, derived once. `None` keeps the default.
#[derive(Debug)]
pub struct ValidatedOptions {
    pub line_width: Option<LineWidth>,
    pub indent_width: Option<IndentWidth>,
    pub chain_break_after: Option<Vec<String>>,
    pub import_order: Option<ImportOrder>,
}

/// The validation gate between a filled [`FormatConfig`] and its options.
///
/// # Errors
///
/// Returns an error if a width is out of range, a `chain-break-after` entry
/// matches no method name, or the import order is invalid.
pub fn validate(
    config: &FormatConfig,
    path: Option<&Path>,
) -> Result<ValidatedOptions, ConfigError> {
    let invalid =
        |key, message| ConfigError::OptionValue { path: path.map(Path::to_path_buf), key, message };
    Ok(ValidatedOptions {
        line_width: config
            .line_width
            .map(line_width)
            .transpose()
            .map_err(|message| invalid("line-width", message))?,
        indent_width: config
            .indent_width
            .map(indent_width)
            .transpose()
            .map_err(|message| invalid("indent-width", message))?,
        chain_break_after: config
            .chain_break_after
            .as_deref()
            .map(chain_break_after)
            .transpose()
            .map_err(|message| invalid("chain-break-after", message))?,
        import_order: to_import_order(config, path)?,
    })
}

/// Check `value` against the `line-width` range.
///
/// # Errors
///
/// Returns the range and `value` if it is outside the range.
pub fn line_width(value: usize) -> Result<LineWidth, String> {
    let width = u16::try_from(value).ok().and_then(|value| LineWidth::try_from(value).ok());
    width.ok_or_else(|| {
        format!("must be between {} and {}; got {value}", LineWidth::MIN, LineWidth::MAX)
    })
}

/// Check `value` against the `indent-width` range.
///
/// # Errors
///
/// Returns the range and `value` if it is outside the range.
pub fn indent_width(value: usize) -> Result<IndentWidth, String> {
    let width = u8::try_from(value).ok().and_then(|value| IndentWidth::try_from(value).ok());
    width.ok_or_else(|| {
        format!("must be between {} and {}; got {value}", IndentWidth::MIN, IndentWidth::MAX)
    })
}

/// Check that each `chain-break-after` entry matches some method name.
///
/// # Errors
///
/// Returns the first entry that no method name can match.
pub fn chain_break_after(names: &[String]) -> Result<Vec<String>, String> {
    match names.iter().find(|name| !matches_some_method_name(name)) {
        Some(name) => Err(format!("{name:?} matches no method name")),
        None => Ok(names.to_vec()),
    }
}

/// Whether some method name matches `pattern`, in which `*` matches any run of
/// characters. `$` stands in for `*`: it can stand anywhere in an identifier,
/// and no keyword contains it.
fn matches_some_method_name(pattern: &str) -> bool {
    is_identifier(&pattern.cow_replace('*', "$"))
}

/// Whether `name` is an identifier without ignorable characters, which the
/// lexer drops from the names it reads, so no name in source keeps one.
pub(super) fn is_identifier(name: &str) -> bool {
    name.starts_with(is_identifier_start)
        && name.chars().all(|ch| matches!(identifier_part(ch), Some(IdentifierPart::Significant)))
        && TokenKind::match_keyword(name).is_identifier()
}
