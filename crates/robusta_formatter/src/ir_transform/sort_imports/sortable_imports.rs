use std::ops::Range;

use super::group_matcher::ImportSortKey;

pub struct FormattedImports<'a> {
    pub start: usize,
    pub items: Vec<SortableImport<'a>>,
}

pub struct SortableImport<'a> {
    pub key: ImportSortKey<'a>,
    pub elements: Range<usize>,
    /// Whether a blank line precedes the import or the comments leading it in the source.
    pub blank_before: bool,
}
