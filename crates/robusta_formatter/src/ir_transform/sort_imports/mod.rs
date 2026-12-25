// Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/crates/oxc_formatter/src/ir_transform/sort_imports/mod.rs

mod group_matcher;
pub mod options;
mod sortable_imports;

pub use group_matcher::import_sort_key;
pub use sortable_imports::{FormattedImports, SortableImport};

use crate::formatter::prelude::*;
use robusta_allocator::Vec as ArenaVec;
use robusta_formatter_core::{FormatElement, LabelId, LineMode, Tag};

use crate::JavaLabels;

/// Sorts a run of formatted imports in place.
///
/// A comment directly above an import, or on its line, moves with it. One
/// followed by a blank line stays after the same number of imports. A `;` that
/// stands alone goes after them all.
pub fn sort_imports_chunk(f: &mut JavaFormatter<'_, '_>, imports: FormattedImports<'_>) {
    let FormattedImports { start: chunk_start, mut items, semicolon_line } = imports;
    // Each run of detached comments, after the number of imports before it.
    let mut detached = Vec::new();
    let mut import_count = 0;
    let mut tail = 0..0;
    let import_label = LabelId::of(JavaLabels::ImportDeclaration);
    for item in &mut items {
        let start = item.elements.start;
        let end = item.elements.end;
        let mut label_depth = 0;
        let mut seen_import = false;
        let mut detached_end = start;
        let mut tail_start = end;
        for (index, element) in f.elements()[start..end].iter().enumerate() {
            match element {
                FormatElement::Tag(Tag::StartLabelled(label)) => {
                    seen_import |= *label == import_label;
                    label_depth += 1;
                }
                FormatElement::Tag(Tag::EndLabelled) => label_depth -= 1,
                FormatElement::Line(LineMode::Empty) if label_depth == 0 && !seen_import => {
                    detached_end = start + index + 1;
                }
                FormatElement::Tag(Tag::StartLineSuffix)
                    if label_depth == 0
                        && seen_import
                        && matches!(
                            f.elements().get(start + index + 1),
                            Some(FormatElement::Line(LineMode::Hard | LineMode::Empty))
                        ) =>
                {
                    tail_start = start + index;
                    break;
                }
                _ => {}
            }
        }
        if start < detached_end {
            detached.push((import_count, start..detached_end));
        }
        import_count += usize::from(item.key.is_some());
        item.elements = detached_end..tail_start;
        if tail_start < end {
            tail = tail_start..end;
        }
    }
    items.sort_by(|left, right| {
        left.key.is_none().cmp(&right.key.is_none()).then_with(|| left.key.cmp(&right.key))
    });
    let mut detached = detached.into_iter().peekable();
    let mut sorted =
        ArenaVec::with_capacity_in(f.elements().len() - chunk_start + items.len(), &f.allocator());
    let mut previous_group = None;
    for (index, item) in items.iter().enumerate() {
        let group = item.key.as_ref().map(|key| (key.section, key.group));
        if let Some(previous) = previous_group {
            sorted.push(FormatElement::Line(if previous != group {
                LineMode::Empty
            } else if group.is_none() {
                semicolon_line
            } else {
                LineMode::Hard
            }));
        }
        while let Some((_, comments)) = detached.next_if(|(slot, _)| *slot <= index) {
            sorted.extend(f.elements()[comments].iter().cloned());
        }
        sorted.extend(f.elements()[item.elements.clone()].iter().cloned());
        previous_group = Some(group);
    }
    sorted.extend(f.elements()[tail].iter().cloned());
    f.replace_end(chunk_start, &sorted);
}
