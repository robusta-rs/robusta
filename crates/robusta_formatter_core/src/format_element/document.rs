use std::ops::Deref;

use rustc_hash::FxHashSet;

use robusta_allocator::Vec as ArenaVec;

use crate::{PrintResult, Printed, Printer, PrinterOptions};

use super::{
    FormatElement, FormatElements, Interned,
    tag::{LabelId, Tag, TagKind},
};

/// A formatted document.
#[derive(Debug, Clone, Eq, PartialEq, Default)]
pub struct Document<'a> {
    elements: &'a [FormatElement<'a>],
}

impl<'a> Document<'a> {
    /// Creates a new document from the given elements.
    pub fn new(elements: ArenaVec<'a, FormatElement<'a>>) -> Self {
        Self { elements: elements.into_arena_slice() }
    }

    /// Returns the format elements that make up this document.
    pub fn elements(&self) -> &'a [FormatElement<'a>] {
        self.elements
    }

    /// Prints the document: hands the elements to the `Printer`,
    /// which propagates group expansion itself, one group at a time as it reaches it (`format_element/flat.rs`).
    ///
    /// The single home of the print sequence: `Formatted::print` delegates here.
    ///
    /// # Errors
    /// Returns `PrintError` if the document contains invalid structure.
    pub fn print(self, source_size_hint: usize, options: PrinterOptions) -> PrintResult<Printed> {
        Printer::with_capacity(source_size_hint, options).print(self.elements())
    }
}

impl<'a> Deref for Document<'a> {
    type Target = [FormatElement<'a>];

    fn deref(&self) -> &Self::Target {
        self.elements
    }
}

/// Whether `elements` hold a break, or with `measured_flat` false, one that is not
/// [measured flat](crate::builders::ExpandParent::measured_flat).
///
/// `walked` holds the interned content met inside conditional content, which is often
/// written for both modes of a group: walked for each, it would be walked twice as often
/// for each level of nesting.
fn will_break<'e, 'a>(
    elements: &'e [FormatElement<'a>],
    in_conditional: bool,
    measured_flat: bool,
    walked: &mut FxHashSet<&'e Interned<'a>>,
) -> bool {
    use Tag::{EndConditionalContent, EndLineSuffix, StartConditionalContent, StartLineSuffix};
    let mut ignore_depth = 0usize;
    let mut conditional_depth = usize::from(in_conditional);

    for element in elements {
        match element {
            // Line suffix: Ignore its content, except for direct `Line` elements (see below)
            FormatElement::Tag(StartLineSuffix) => {
                ignore_depth += 1;
            }
            FormatElement::Tag(EndLineSuffix) => {
                ignore_depth -= 1;
            }
            // No `ignore_depth` guard on purpose: like Prettier's `willBreak`,
            // a line that expands its group counts even directly inside a line suffix.
            FormatElement::Line(line) if line.propagates_expand() => {
                return true;
            }
            _ if ignore_depth > 0 => {}
            FormatElement::Tag(StartConditionalContent(_)) => {
                conditional_depth += 1;
            }
            FormatElement::Tag(EndConditionalContent) => {
                conditional_depth -= 1;
            }
            FormatElement::Interned(interned) => {
                let in_conditional = conditional_depth > 0;
                // A walk that found a break has ended, so walked content holds none
                if (!in_conditional || walked.insert(interned))
                    && will_break(interned, in_conditional, measured_flat, walked)
                {
                    return true;
                }
            }
            FormatElement::BestFitting(best_fitting) => {
                if will_break(
                    best_fitting.most_flat(),
                    conditional_depth > 0,
                    measured_flat,
                    walked,
                ) {
                    return true;
                }
            }
            FormatElement::ExpandParentMeasuredFlat => {
                if measured_flat {
                    return true;
                }
            }
            element if element.will_break() => {
                return true;
            }
            _ => {}
        }
    }

    debug_assert_eq!(ignore_depth, 0, "Unclosed start container");

    false
}

impl FormatElements for [FormatElement<'_>] {
    fn will_break(&self) -> bool {
        will_break(self, false, true, &mut FxHashSet::default())
    }

    fn will_break_measured_flat(&self) -> bool {
        self.will_break() && !will_break(self, false, false, &mut FxHashSet::default())
    }

    fn may_directly_break(&self) -> bool {
        fn may_break(elements: &[FormatElement<'_>], measure_flat: bool) -> bool {
            use Tag::{EndGroup, EndLineSuffix, StartGroup, StartLineSuffix};
            let mut suffix_depth = 0usize;
            let mut flat_depth = usize::from(measure_flat);

            for element in elements {
                match element {
                    FormatElement::Tag(StartLineSuffix) => suffix_depth += 1,
                    FormatElement::Tag(EndLineSuffix) => suffix_depth -= 1,
                    // A fallback cannot contribute a soft break to a surrounding layout.
                    FormatElement::Tag(StartGroup(group))
                        if flat_depth > 0 || group.mode().is_fallback() =>
                    {
                        flat_depth += 1;
                    }
                    FormatElement::Tag(EndGroup) if flat_depth > 0 => flat_depth -= 1,
                    FormatElement::Line(line)
                        if suffix_depth == 0 && (flat_depth == 0 || line.will_break()) =>
                    {
                        return true;
                    }
                    FormatElement::Interned(interned)
                        if suffix_depth == 0 && may_break(interned, flat_depth > 0) =>
                    {
                        return true;
                    }
                    _ => {}
                }
            }

            debug_assert_eq!(suffix_depth, 0, "Unclosed line suffix");
            debug_assert_eq!(flat_depth, usize::from(measure_flat), "Unclosed group");
            false
        }

        may_break(self, false)
    }

    fn has_label(&self, expected: LabelId) -> bool {
        self.first().is_some_and(|element| element.has_label(expected))
    }

    fn start_tag(&self, kind: TagKind) -> Option<&Tag> {
        fn traverse_slice<'a>(
            slice: &'a [FormatElement],
            kind: TagKind,
            depth: &mut usize,
        ) -> Option<&'a Tag> {
            for element in slice.iter().rev() {
                match element {
                    FormatElement::Tag(tag) if tag.kind() == kind => {
                        if tag.is_start() {
                            if *depth == 0 {
                                // Invalid document
                                return None;
                            } else if *depth == 1 {
                                return Some(tag);
                            }
                            *depth -= 1;
                        } else {
                            *depth += 1;
                        }
                    }
                    FormatElement::Interned(interned) => {
                        match traverse_slice(interned, kind, depth) {
                            Some(start) => {
                                return Some(start);
                            }
                            // Reached end or invalid document
                            None if *depth == 0 => {
                                return None;
                            }
                            _ => {
                                // continue with other elements
                            }
                        }
                    }
                    _ => {}
                }
            }

            None
        }

        // Assert that the document ends at a tag with the specified kind;
        let _ = self.end_tag(kind);

        let mut depth = 0usize;

        traverse_slice(self, kind, &mut depth)
    }

    fn end_tag(&self, kind: TagKind) -> Option<&Tag> {
        self.last().and_then(|element| element.end_tag(kind))
    }
}

#[cfg(test)]
mod tests {
    use robusta_allocator::{Allocator, Vec as ArenaVec};

    use crate::{
        FormatElement, FormatElements, LineMode, PrintMode, Tag,
        format_element::{Interned, tag::Condition},
    };

    #[test]
    fn will_break_deeply_nested_interned() {
        let allocator = &Allocator::new();

        for (line, expected) in
            [(LineMode::Soft, false), (LineMode::Hard, true), (LineMode::HardWithoutExpand, false)]
        {
            let mut elements = ArenaVec::from_iter_in([FormatElement::Line(line)], &allocator);

            // The non-breaking path must traverse each interned slice only once.
            // Repeating it after a failed match guard makes this exponential in depth.
            for _ in 0..64 {
                elements = ArenaVec::from_iter_in(
                    [FormatElement::Interned(Interned::new(elements))],
                    &allocator,
                );
            }

            assert_eq!(elements.will_break(), expected);
        }
    }

    #[test]
    fn a_break_measured_flat_counts_until_another_joins_it() {
        let measured_flat = FormatElement::ExpandParentMeasuredFlat;
        for (elements, breaks, breaks_measured_flat) in [
            (vec![FormatElement::Space], false, false),
            (vec![measured_flat.clone()], true, true),
            (vec![measured_flat.clone(), FormatElement::ExpandParent], true, false),
            (vec![FormatElement::Line(LineMode::Hard), measured_flat], true, false),
        ] {
            assert_eq!(elements.will_break(), breaks, "{elements:?}");
            assert_eq!(elements.will_break_measured_flat(), breaks_measured_flat, "{elements:?}");
        }
    }

    #[test]
    fn will_break_walks_content_shared_by_conditional_content_once() {
        let allocator = &Allocator::new();

        for (line, expected) in [(LineMode::Soft, false), (LineMode::Hard, true)] {
            let mut elements = ArenaVec::from_iter_in([FormatElement::Line(line)], &allocator);

            // Walked for each mode, the content would be walked 2^64 times.
            for _ in 0..64 {
                let content = Interned::new(elements);
                let written_for = |mode| {
                    [
                        FormatElement::Tag(Tag::StartConditionalContent(Condition::new(mode))),
                        FormatElement::Interned(content.clone()),
                        FormatElement::Tag(Tag::EndConditionalContent),
                    ]
                };
                elements = ArenaVec::from_iter_in(
                    [PrintMode::Expanded, PrintMode::Flat].into_iter().flat_map(written_for),
                    &allocator,
                );
            }

            assert_eq!(elements.will_break(), expected);
        }
    }
}
