// Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/crates/oxc_formatter/src/ir_transform/sort_imports/mod.rs

mod group_matcher;
pub mod options;
mod sortable_imports;

use std::ops::Range;

pub use group_matcher::import_sort_key;
pub use sortable_imports::{FormattedImports, SortableImport};

use crate::formatter::prelude::*;
use robusta_allocator::Vec as ArenaVec;
use robusta_ast::{LintDirectiveKind, parse_lint_directive};
use robusta_formatter_core::{FormatElement, LabelId, LineMode, Tag};

use crate::JavaLabels;

/// Sorts a run of formatted imports in place.
///
/// Lines that hold a lint range comment keep their place, and so do an
/// import whose line holds one, an import whose line ends in a
/// `robusta-disable-next-line` comment, and the import after it. The imports
/// between kept lines are sorted apart, as Oxc sorts them around a comment
/// line when it partitions by comment.
///
/// A blank line separates two groups, except after a
/// `robusta-disable-next-line` comment, where the source decides, so that the
/// comment silences the same line.
pub fn sort_imports_chunk(f: &mut JavaFormatter<'_, '_>, imports: FormattedImports<'_>) {
    let FormattedImports { start: chunk_start, mut items } = imports;
    let mut slots = Vec::with_capacity(items.len());
    let mut tail = 0..0;
    let mut segment_start = 0;
    let mut previous_stays = false;
    let mut keeps_next = false;
    for index in 0..items.len() {
        let parts = ImportParts::new(f.elements(), items[index].elements.clone());
        let stays = parts.stays || keeps_next;
        if index > 0 && (stays || previous_stays || !parts.kept_lines.is_empty()) {
            sort_segment(&mut items[segment_start..index]);
            segment_start = index;
        }
        let line_before = keeps_next.then_some(if items[index].blank_before {
            LineMode::Empty
        } else {
            LineMode::Hard
        });
        previous_stays = stays;
        keeps_next = parts.keeps_next;
        items[index].elements = parts.import;
        if !parts.tail.is_empty() {
            tail = parts.tail;
        }
        slots.push(Slot { line_before, kept_lines: parts.kept_lines, detached: parts.detached });
    }
    sort_segment(&mut items[segment_start..]);

    let mut sorted =
        ArenaVec::with_capacity_in(f.elements().len() - chunk_start + items.len(), &f.allocator());
    let mut previous_group = None;
    for (item, slot) in items.iter().zip(slots) {
        let group = (item.key.section, item.key.group);
        if let Some(previous) = previous_group {
            let group_line = if previous == group { LineMode::Hard } else { LineMode::Empty };
            sorted.push(FormatElement::Line(slot.line_before.unwrap_or(group_line)));
        }
        if !slot.kept_lines.is_empty() {
            sorted.extend(f.elements()[slot.kept_lines].iter().cloned());
            sorted.push(FormatElement::Line(LineMode::Hard));
        }
        sorted.extend(f.elements()[slot.detached].iter().cloned());
        sorted.extend(f.elements()[item.elements.clone()].iter().cloned());
        previous_group = Some(group);
    }
    sorted.extend(f.elements()[tail].iter().cloned());
    f.replace_end(chunk_start, &sorted);
}

fn sort_segment(items: &mut [SortableImport<'_>]) {
    items.sort_by(|left, right| left.key.cmp(&right.key));
}

/// What stays at an import's position in the run, whichever import sorts there.
struct Slot {
    /// The line break after a `robusta-disable-next-line` comment.
    line_before: Option<LineMode>,
    kept_lines: Range<usize>,
    detached: Range<usize>,
}

/// The parts of one formatted import, in order.
struct ImportParts {
    /// Leading lines up to the last one that holds a lint range comment.
    kept_lines: Range<usize>,
    /// Leading comments separated from the import by a blank line.
    detached: Range<usize>,
    /// The import with the comments that move with it.
    import: Range<usize>,
    /// Comments after the run's last import on lines of their own.
    tail: Range<usize>,
    /// The import's line holds a lint range comment or ends in a
    /// `robusta-disable-next-line` comment.
    stays: bool,
    /// The import's line ends in a `robusta-disable-next-line` comment.
    keeps_next: bool,
}

impl ImportParts {
    fn new(elements: &[FormatElement<'_>], range: Range<usize>) -> Self {
        let import_label = LabelId::of(JavaLabels::ImportDeclaration);
        let comment_label = LabelId::of(JavaLabels::Comment);
        let Range { start, end } = range;
        let mut label_depth = 0;
        let mut seen_import = false;
        let mut comment_start = None;
        let mut range_comment_line = false;
        let mut kept_end = start;
        let mut detached_end = start;
        let mut tail_start = end;
        let mut stays = false;
        let mut keeps_next = false;
        for (index, element) in elements[start..end].iter().enumerate() {
            let index = start + index;
            match element {
                FormatElement::Tag(Tag::StartLabelled(label)) => {
                    label_depth += 1;
                    if *label == import_label {
                        seen_import = true;
                        stays |= range_comment_line;
                    } else if *label == comment_label {
                        comment_start = Some(index);
                    }
                }
                FormatElement::Tag(Tag::EndLabelled) => {
                    label_depth -= 1;
                    let Some(comment_start) = comment_start.take() else {
                        continue;
                    };
                    let first_text =
                        elements[comment_start..index].iter().find_map(|element| match element {
                            FormatElement::Text { text, .. } => Some(text.as_str()),
                            _ => None,
                        });
                    match first_text.and_then(lint_directive) {
                        Some(LintDirectiveKind::Disable | LintDirectiveKind::Enable) => {
                            if seen_import {
                                stays = true;
                            } else {
                                range_comment_line = true;
                            }
                        }
                        Some(LintDirectiveKind::DisableNextLine) if seen_import => {
                            stays = true;
                            keeps_next = true;
                        }
                        _ => {}
                    }
                }
                FormatElement::Line(mode @ (LineMode::Hard | LineMode::Empty))
                    if label_depth == 0 && !seen_import =>
                {
                    if range_comment_line {
                        kept_end = index;
                        range_comment_line = false;
                    }
                    if *mode == LineMode::Empty {
                        detached_end = index + 1;
                    }
                }
                FormatElement::Tag(Tag::StartLineSuffix)
                    if label_depth == 0
                        && seen_import
                        && matches!(
                            elements.get(index + 1),
                            Some(FormatElement::Line(LineMode::Hard | LineMode::Empty))
                        ) =>
                {
                    tail_start = index;
                    break;
                }
                _ => {}
            }
        }
        let import_start = detached_end.max(kept_end);
        Self {
            kept_lines: start..kept_end,
            detached: kept_end..import_start,
            import: import_start..tail_start,
            tail: tail_start..end,
            stays,
            keeps_next,
        }
    }
}

/// The lint directive a formatted comment's first line starts with, read as
/// the linter reads the comment's text.
fn lint_directive(text: &str) -> Option<LintDirectiveKind> {
    let body = text
        .strip_prefix("//")
        .or_else(|| text.strip_prefix("/*").map(|body| body.strip_suffix("*/").unwrap_or(body)))?;
    parse_lint_directive(body.trim_start()).map(|(kind, _)| kind)
}
