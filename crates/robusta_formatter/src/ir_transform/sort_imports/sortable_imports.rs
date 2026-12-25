use std::ops::Range;

use robusta_formatter_core::LineMode;

use super::group_matcher::ImportSortKey;

pub struct FormattedImports<'a> {
    pub start: usize,
    pub items: Vec<SortableImport<'a>>,
    /// The line break after each `;` that stands alone.
    pub semicolon_line: LineMode,
}

pub struct SortableImport<'a> {
    /// `None` for a `;` that stands alone, which follows every import.
    pub key: Option<ImportSortKey<'a>>,
    pub elements: Range<usize>,
}
