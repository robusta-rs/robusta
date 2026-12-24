use std::ops::Range;

use super::group_matcher::ImportSortKey;

pub struct FormattedImports<'a> {
    pub start: usize,
    pub items: Vec<SortableImport<'a>>,
}

pub struct SortableImport<'a> {
    pub key: ImportSortKey<'a>,
    pub elements: Range<usize>,
}
