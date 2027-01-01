//! What the printer notes about a group when it first reaches it, in the group's bits (next to its mode):
//! whether it expands (Prettier's `propagateBreaks`, one group at a time instead of a walk over the whole document),
//! and, when it does not, a "flat summary": what printing it flat does to the line.
//! A fits measurement skips a group with a summary in O(1) instead of walking its elements.
//!
//! A group has a summary only if its effect is the same wherever it is measured:
//! no line that breaks when flat, no multiline text, no line suffix (boundary), no line indent,
//! no conditional content reading another group's mode or ending in another slice than it starts,
//! no group that expands alone, no first text without width.
//! A tag whose effect outlives the group gives no summary either:
//! using the summary must leave the printer as walking the group would.
//! The end of a group that fits its last line checks the line, so it gives no summary.
//!
//! The printer tests check this: each prints its document with the summaries, then again without them
//! (`without_summaries`), and requires the same output.
//! A change to what gives a summary comes with a printer test of the IR shape it concerns,
//! written by hand when the builders cannot write it (content that crosses an `Interned`).

use rustc_hash::FxHashSet;

use crate::GroupId;

use super::{
    FormatElement, FormatElements, Interned, LineMode, PrintMode,
    tag::{Group, GroupMode, LINE_SUFFIX_EXPANDS, ONLY_LINE_SUFFIXES_EXPAND, PROPAGATED, Tag},
};

/// A group in it that [nests layouts](Group::nests_layouts) decides its layout again when printed in a flat group.
const NESTED_LAYOUTS: u32 = 1 << 1;
/// Expansion is propagated into this group and all groups in it.
const COMPUTED: u32 = 1 << 2;
/// The fields below are valid.
const KNOWN: u32 = 1 << 3;
const LEAD_SPACE: u32 = 1 << 4;
const LEAD_LINE: u32 = 1 << 5;
const TRAIL_SPACE: u32 = 1 << 6;
const TRAIL_LINE: u32 = 1 << 7;
const NESTED_IDS: u32 = 1 << 8;
/// (bit 9 is `HAS_TEXT` while summarizing;
/// in an expanded group, bits 9 and 10 are `LINE_SUFFIX_EXPANDS` and `ONLY_LINE_SUFFIXES_EXPAND`)
const WIDTH_SHIFT: u32 = 10;
const WIDTH_MAX: u32 = 0xFF;
/// Number of elements up to the end tag, plus one. 0: not in one slice, or too long.
const LEN_SHIFT: u32 = 18;
const LEN_MAX: u32 = (1 << 14) - 1;
// The fields do not overlap and fit in the `u32` of a `Group`: `PROPAGATED` and flags (bits 0-9), width, length
const _: () = assert!(
    PROPAGATED < NESTED_LAYOUTS
        && NESTED_LAYOUTS < COMPUTED
        && NESTED_IDS < 1 << 9
        && 1 << 9 < 1 << WIDTH_SHIFT
);
const _: () = assert!(
    WIDTH_MAX >> 8 == 0 && WIDTH_SHIFT + 8 == LEN_SHIFT && LEN_MAX >> (32 - LEN_SHIFT) == 0
);

// The same flags in a `Flat`
const F_LEAD_SPACE: u64 = LEAD_SPACE as u64;
const F_LEAD_LINE: u64 = LEAD_LINE as u64;
const F_TRAIL_SPACE: u64 = TRAIL_SPACE as u64;
const F_TRAIL_LINE: u64 = TRAIL_LINE as u64;
const F_NESTED_IDS: u64 = NESTED_IDS as u64;
const F_NESTED_LAYOUTS: u64 = NESTED_LAYOUTS as u64;

/// What a run of elements does to the line when printed flat, in the bits of a `Group` (`PROPAGATED` is 0).
/// `UNKNOWN` takes the place of `COMPUTED` while a run is being summarized,
/// and the width is not capped.
#[derive(Debug, Clone, Copy)]
pub struct Flat(u64);

const UNKNOWN: u64 = 1 << 2;
const HAS_TEXT: u64 = 1 << 9;
const FLAGS: u64 = (1 << WIDTH_SHIFT) - 1;
/// Beyond any line: no summary.
const WIDTH_LIMIT: u64 = 1 << 24;

impl Flat {
    const EMPTY: Self = Self(0);

    #[inline]
    pub fn nested_ids(self) -> bool {
        self.0 & F_NESTED_IDS != 0
    }

    #[inline]
    pub fn nested_layouts(self) -> bool {
        self.0 & F_NESTED_LAYOUTS != 0
    }

    /// A `Space` before the first text: counts if the line is not empty.
    #[inline]
    pub fn lead_space(self) -> bool {
        self.0 & F_LEAD_SPACE != 0
    }

    /// A flat `SoftOrSpace` line before the first text.
    #[inline]
    pub fn lead_line(self) -> bool {
        self.0 & F_LEAD_LINE != 0
    }

    #[inline]
    pub fn trail_space(self) -> bool {
        self.0 & F_TRAIL_SPACE != 0
    }

    #[inline]
    pub fn trail_line(self) -> bool {
        self.0 & F_TRAIL_LINE != 0
    }

    /// From the start of the first text to the end of the last one. 0: no text.
    #[inline]
    #[expect(clippy::cast_possible_truncation, reason = "the width is capped at `WIDTH_LIMIT`")]
    pub fn width(self) -> u32 {
        (self.0 >> WIDTH_SHIFT) as u32
    }

    #[inline]
    fn space(&mut self) {
        self.0 |= if self.0 & HAS_TEXT != 0 { F_TRAIL_SPACE } else { F_LEAD_SPACE };
    }

    #[inline]
    fn line(&mut self) {
        self.0 |= if self.0 & HAS_TEXT != 0 { F_TRAIL_LINE } else { F_LEAD_LINE };
    }

    #[inline]
    fn text(&mut self, width: u32) {
        let bits = self.0;
        let width = u64::from(width);
        if bits & HAS_TEXT != 0 {
            let space = u64::from(bits & (F_TRAIL_SPACE | F_TRAIL_LINE) != 0);
            let mut bits =
                (bits & !(F_TRAIL_SPACE | F_TRAIL_LINE)) + ((space + width) << WIDTH_SHIFT);
            if bits >> WIDTH_SHIFT >= WIDTH_LIMIT {
                bits = (bits & FLAGS) | UNKNOWN | (WIDTH_LIMIT << WIDTH_SHIFT);
            }
            self.0 = bits;
        } else {
            // Whether the line is still empty after a text without width depends on what precedes it
            let unknown = if width == 0 { UNKNOWN } else { 0 };
            self.0 = bits | HAS_TEXT | unknown | (width << WIDTH_SHIFT);
        }
    }

    #[inline]
    fn then(&mut self, next: Self) {
        self.0 |= next.0 & (UNKNOWN | F_NESTED_IDS | F_NESTED_LAYOUTS);
        if next.0 & F_LEAD_SPACE != 0 {
            self.space();
        }
        if next.0 & F_LEAD_LINE != 0 {
            self.line();
        }
        if next.0 & HAS_TEXT != 0 {
            self.text(next.width());
            self.0 |= next.0 & (F_TRAIL_SPACE | F_TRAIL_LINE);
        }
    }

    /// [`Self::then`] for the content of `group`, which notes the group itself if it has an id
    /// or nests layouts.
    #[inline]
    fn then_group(&mut self, group: &Group, inner: Self) {
        self.then(inner);
        if group.id().is_some() {
            self.0 |= F_NESTED_IDS;
        }
        if group.nests_layouts() {
            self.0 |= F_NESTED_LAYOUTS;
        }
    }

    /// The bits of a group but `PROPAGATED`.
    #[inline]
    #[expect(clippy::cast_possible_truncation, reason = "the flags are in the low 10 bits")]
    fn pack(self, len: Option<usize>) -> u32 {
        let len = len
            .and_then(|len| u32::try_from(len).ok())
            .filter(|&len| len < LEN_MAX)
            .map_or(0, |len| len + 1);
        let flags = self.0 as u32;
        let mut bits = COMPUTED | (len << LEN_SHIFT) | (flags & (NESTED_IDS | NESTED_LAYOUTS));
        if self.0 & UNKNOWN == 0 && len != 0 && self.width() <= WIDTH_MAX {
            bits |= KNOWN
                | (flags & (LEAD_SPACE | LEAD_LINE | TRAIL_SPACE | TRAIL_LINE))
                | (self.width() << WIDTH_SHIFT);
        }
        bits
    }

    /// The summary of a computed group.
    #[inline]
    fn unpack(group: &Group) -> Self {
        let bits = group.bits();
        let mut flat = u64::from(
            bits & (LEAD_SPACE
                | LEAD_LINE
                | TRAIL_SPACE
                | TRAIL_LINE
                | NESTED_IDS
                | NESTED_LAYOUTS),
        );
        let width = u64::from((bits >> WIDTH_SHIFT) & WIDTH_MAX);
        if width > 0 {
            flat |= HAS_TEXT | (width << WIDTH_SHIFT);
        }
        if bits & KNOWN == 0 {
            flat |= UNKNOWN;
        }
        Self(flat)
    }
}

impl Group {
    /// Expands the group, whose bits hold only how it expands from then on.
    fn propagate_expansion(&self) {
        let line_suffix_bits = LINE_SUFFIX_EXPANDS | ONLY_LINE_SUFFIXES_EXPAND;
        self.set_bits(self.bits() & line_suffix_bits | PROPAGATED | COMPUTED);
    }

    /// Whether the mode is final: an expanded group stays expanded.
    #[inline]
    pub(crate) fn is_computed(&self) -> bool {
        self.bits() & COMPUTED != 0 || !self.mode().is_flat()
    }

    /// The flat summary and the number of elements up to the end tag.
    #[inline]
    pub(crate) fn flat(&self) -> Option<(Flat, usize)> {
        #[cfg(test)]
        if SUMMARIES_OFF.get() {
            return None;
        }
        let bits = self.bits();
        if bits & KNOWN == 0 {
            return None;
        }
        Some((Flat::unpack(self), len_of(bits)?))
    }

    /// The number of elements up to the end tag, if computed and known.
    #[inline]
    fn computed_len(&self) -> Option<usize> {
        let bits = self.bits();
        if bits & COMPUTED == 0 {
            return None;
        }
        len_of(bits)
    }
}

#[cfg(test)]
thread_local! {
    static SUMMARIES_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with every flat summary ignored: a group is measured and printed element by element,
/// for tests comparing that with the fast paths.
#[cfg(test)]
pub fn without_summaries<R>(f: impl FnOnce() -> R) -> R {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            SUMMARIES_OFF.set(false);
        }
    }
    SUMMARIES_OFF.set(true);
    let _reset = Reset;
    f()
}

/// The length field of a group's bits: `None` when not known.
#[inline]
fn len_of(bits: u32) -> Option<usize> {
    (bits >> LEN_SHIFT).checked_sub(1).map(|len| len as usize)
}

/// What a tag does in a group printed flat. The one place that decides it, for every tag:
/// the analysis gives a group holding an `Unsupported` one no summary, and `Printer::print_flat` skips the `Neutral` ones.
#[derive(Debug, Clone, Copy)]
pub enum FlatTag<'a> {
    StartGroup(&'a Group),
    EndGroup,
    /// Conditional content on the enclosing group's mode: printed when flat, or left out
    StartConditional(PrintMode),
    EndConditional,
    /// Conditional content on another group's mode, or a line suffix: what it prints only the printer knows
    StartOpaque,
    EndLineSuffix,
    /// The start of an `indent_if_group_breaks`: it indents only the lines inside it, but reads its group's mode
    IndentIfGroupBreaks(GroupId),
    /// Acts on line breaks only, or ends a scope above: nothing when flat
    Neutral,
    /// Outlasts the group
    Unsupported,
}

impl Tag {
    #[inline(always)]
    pub fn flat(&self) -> FlatTag<'_> {
        match self {
            Tag::StartGroup(group) => FlatTag::StartGroup(group),
            Tag::EndGroup => FlatTag::EndGroup,
            Tag::StartConditionalContent(condition) => match condition.group_id {
                None => FlatTag::StartConditional(condition.mode),
                Some(_) => FlatTag::StartOpaque,
            },
            Tag::EndConditionalContent => FlatTag::EndConditional,
            Tag::StartLineSuffix => FlatTag::StartOpaque,
            Tag::EndLineSuffix => FlatTag::EndLineSuffix,
            Tag::StartIndentIfGroupBreaks(id) => FlatTag::IndentIfGroupBreaks(*id),
            // A `dedent` with no indention to drop still restores the one an enclosing `dedent` dropped
            // (`end_dedent`), for the lines after the group
            Tag::StartDedent | Tag::EndDedent => FlatTag::Unsupported,
            // An `align_to_column` and an `indent_from_line` read the line, but only for the lines inside them
            Tag::StartIndent
            | Tag::EndIndent
            | Tag::StartAlign(_)
            | Tag::EndAlign
            | Tag::StartAlignToColumn
            | Tag::EndAlignToColumn
            | Tag::StartIndentFromLine(_)
            | Tag::EndIndentFromLine
            | Tag::StartPrefix(_)
            | Tag::EndPrefix
            | Tag::EndIndentIfGroupBreaks(_)
            | Tag::StartFill
            | Tag::EndFill
            | Tag::StartEntry
            | Tag::EndEntry
            | Tag::StartLabelled(_)
            | Tag::EndLabelled
            | Tag::StartOrdersLayouts(..)
            | Tag::EndOrdersLayouts(_) => FlatTag::Neutral,
        }
    }
}

/// Whether the content of a group of `len` elements, from `start` in `elements`, ends there.
#[inline]
pub fn ends_group_at(elements: &[FormatElement<'_>], start: usize, len: usize) -> bool {
    matches!(elements.get(start + len), Some(FormatElement::Tag(Tag::EndGroup)))
}

/// Whether something other than a line suffix expands the group whose content goes on with `elements`.
fn expands_without_line_suffixes(elements: &[FormatElement<'_>]) -> bool {
    let mut depth = 0usize;
    let mut after_line_suffix = false;
    for element in elements {
        match element {
            FormatElement::Tag(Tag::EndGroup) if depth == 0 => return false,
            FormatElement::Tag(Tag::EndGroup) => depth -= 1,
            FormatElement::ExpandParent if after_line_suffix => {}
            element if element.will_break() => return true,
            FormatElement::Tag(Tag::StartGroup(_)) => depth += 1,
            _ => {}
        }
        after_line_suffix = matches!(element, FormatElement::Tag(Tag::EndLineSuffix));
    }
    false
}

#[derive(Debug, Clone, Copy)]
enum FrameKind<'a> {
    Group(&'a Group),
    /// A group that expands alone: an expand boundary, printed expanded
    Alone,
    /// A group in a group that expands alone, expanded or after an element that expanded it
    Expanded,
    /// Conditional content printed when flat
    IfFlat,
    /// Conditional content left out when flat
    IfExpanded,
    /// Content whose effect only the printer knows: conditional content with a group id, a line suffix
    Opaque,
    /// A `BestFitting` variant: an expand boundary
    Variant,
}

#[derive(Debug, Clone, Copy)]
struct Frame<'a> {
    kind: FrameKind<'a>,
    /// The enclosing content's summary so far
    saved: Flat,
    /// The slice visit the start tag was seen in
    visit: u32,
    /// Index of the first element of the content in that slice
    start: usize,
}

enum Walk {
    /// The slice ended.
    End(Flat),
    /// The number of open frames is down to what was asked for.
    Closed,
    /// Something expands the open groups, up to the innermost variant.
    Expands,
}

/// Analyzes a group when the printer first reaches it: whether it expands, and if not, its flat summary.
///
/// NOTE: Why each group is analyzed when the printer reaches it, not in a walk over the whole document
/// - The analysis of a group stops at the first element that expands it, and the groups after that point
///   are analyzed when the printer gets to them, so an expanded group costs no more than a walk would.
/// - A group that does not expand is noted with a flat summary (its width and edges),
///   which lets a fits measurement skip it in O(1): that is where the time comes back, not in the analysis itself.
/// - Content that is never printed, such as the variants not chosen and the content left out, is never analyzed.
/// - A measurement notes the mode of every group with an id it walks into, for the conditional content that reads it:
///   a group with one in it is measured element by element, not skipped (`FitsMeasurer::skip_flat_group`).
/// - A group that nests layouts decides its layout again when printed in a flat group:
///   a group with one in it is printed element by element, not by `Printer::print_flat`.
#[derive(Debug, Default)]
pub struct Analyzer<'a> {
    frames: Vec<Frame<'a>>,
    visits: u32,
    /// The interned content walked in opaque content that expands no group around it, wherever it is.
    walked: FxHashSet<&'a Interned<'a>>,
    /// Number of elements that did not end a walk only because of the group they are in:
    /// one that expands alone, or that fits all lines.
    kept_expansions: u32,
}

impl<'a> Analyzer<'a> {
    /// Decides whether `group` expands, and if not, notes its flat summary and those of the groups in it.
    /// `current` starts with the group's content; `rest` are the slices that follow it, in order.
    ///
    /// The walk ends at the first element that expands the group:
    /// the groups open there expand too, and the groups after it are analyzed when the printer gets to them.
    #[inline(never)]
    pub fn analyze_group(
        &mut self,
        group: &'a Group,
        current: &'a [FormatElement<'a>],
        rest: impl Iterator<Item = &'a [FormatElement<'a>]>,
    ) {
        self.frames.clear();
        self.visits = 0;
        self.frames.push(Frame {
            kind: FrameKind::Group(group),
            saved: Flat::EMPTY,
            visit: 0,
            start: 0,
        });
        let mut flat = Flat::EMPTY;
        for slice in std::iter::once(current).chain(rest) {
            let visit = self.visits;
            self.visits += 1;
            match self.walk(slice, flat, visit, 0) {
                Walk::End(end) => flat = end,
                Walk::Closed => return,
                Walk::Expands => return self.expand(0),
            }
        }
        // Unclosed
        while let Some(frame) = self.frames.pop() {
            flat = Self::end(frame, flat, None);
        }
    }

    /// Expands the groups open from `from` on, and closes them.
    #[cold]
    #[inline(never)]
    fn expand(&mut self, from: usize) {
        for frame in self.frames.drain(from..) {
            if let FrameKind::Group(group) = frame.kind {
                group.propagate_expansion();
            }
        }
    }

    /// An element expands the groups open around it, up to the innermost boundary.
    /// A variant, or the group analyzed, ends the walk: `Some(Walk::Expands)`.
    /// A group that expands alone keeps its walk going to its end, past its expanded groups.
    #[cold]
    #[inline(never)]
    fn expands(&mut self) -> Option<Walk> {
        let boundary = self
            .frames
            .iter()
            .rposition(|frame| matches!(frame.kind, FrameKind::Alone | FrameKind::Variant));
        let Some(boundary) =
            boundary.filter(|&boundary| matches!(self.frames[boundary].kind, FrameKind::Alone))
        else {
            return Some(Walk::Expands);
        };
        self.kept_expansions += 1;
        for frame in &mut self.frames[boundary + 1..] {
            if let FrameKind::Group(group) = frame.kind {
                group.propagate_expansion();
                frame.kind = FrameKind::Expanded;
            }
        }
        None
    }

    /// Whether the innermost group open is one that fits all lines, whose own forced line breaks do not expand it.
    fn in_group_fitting_all_lines(&self) -> bool {
        let group = self.frames.iter().rev().find(|frame| {
            !matches!(frame.kind, FrameKind::IfFlat | FrameKind::IfExpanded | FrameKind::Opaque)
        });
        matches!(group, Some(Frame { kind: FrameKind::Group(group), .. }) if group.fits_all_lines())
    }

    /// Walks `slice` until the number of open frames is down to `until`.
    fn walk(
        &mut self,
        slice: &'a [FormatElement<'a>],
        mut flat: Flat,
        visit: u32,
        until: usize,
    ) -> Walk {
        let mut i = 0;
        while let Some(element) = slice.get(i) {
            i += 1;
            match element {
                FormatElement::Token { text } => {
                    flat.text(u32::try_from(text.len()).unwrap_or(u32::MAX));
                }
                FormatElement::Text { width, .. } => {
                    if width.is_multiline() {
                        if let Some(stop) = self.expands() {
                            return stop;
                        }
                        flat.0 |= UNKNOWN;
                    } else {
                        flat.text(width.value());
                    }
                }
                FormatElement::Space => flat.space(),
                FormatElement::Line(mode) => match mode {
                    LineMode::Soft => {}
                    LineMode::SoftOrSpace => flat.line(),
                    _ => {
                        if mode.propagates_expand() {
                            if self.in_group_fitting_all_lines() {
                                self.kept_expansions += 1;
                            } else if let Some(stop) = self.expands() {
                                return stop;
                            }
                        }
                        flat.0 |= UNKNOWN;
                    }
                },
                FormatElement::ExpandParent => {
                    if matches!(slice[..i - 1].last(), Some(FormatElement::Tag(Tag::EndLineSuffix)))
                        && let Some(Frame { kind: FrameKind::Group(group), .. }) =
                            self.frames.last()
                    {
                        let mut bits = LINE_SUFFIX_EXPANDS;
                        if !expands_without_line_suffixes(&slice[i..]) {
                            bits |= ONLY_LINE_SUFFIXES_EXPAND;
                        }
                        group.set_bits(bits);
                    }
                    if let Some(stop) = self.expands() {
                        return stop;
                    }
                    flat.0 |= UNKNOWN;
                }
                FormatElement::LineSuffixBoundary => {
                    flat.0 |= UNKNOWN;
                }
                FormatElement::Interned(content) => {
                    // Content shared through n levels of `Interned` with two references each would be
                    // walked 2^n times. Conditional content with a group id is written so, for both
                    // modes of its group, and has no summary: it needs only one walk, for what expands.
                    // Elsewhere, content is walked at every reference, for its summary.
                    let opaque =
                        self.frames.iter().any(|frame| matches!(frame.kind, FrameKind::Opaque));
                    if opaque && self.walked.contains(content) {
                        flat.0 |= UNKNOWN;
                        continue;
                    }
                    let kept = self.kept_expansions;
                    let visit = self.visits;
                    self.visits += 1;
                    match self.walk(content, flat, visit, until) {
                        Walk::End(end) => flat = end,
                        stop => return stop,
                    }
                    if opaque && self.kept_expansions == kept {
                        self.walked.insert(content);
                    }
                }
                FormatElement::BestFitting(best_fitting) => {
                    // Flat, it prints as its most flat variant.
                    // The other variants are analyzed when the printer gets to them.
                    let open = self.frames.len();
                    self.frames.push(Frame {
                        kind: FrameKind::Variant,
                        saved: flat,
                        visit: u32::MAX,
                        start: 0,
                    });
                    let visit = self.visits;
                    self.visits += 1;
                    if let Walk::End(mut end) =
                        self.walk(best_fitting.most_flat(), Flat::EMPTY, visit, usize::MAX)
                    {
                        while self.frames.len() > open {
                            let frame = self.frames.pop().unwrap();
                            end = Self::end(frame, end, None);
                        }
                        flat = end;
                    } else {
                        // A variant that expands is not printed flat
                        self.expand(open + 1);
                        self.frames.truncate(open);
                        flat.0 |= UNKNOWN;
                    }
                }
                FormatElement::Tag(tag) => match tag.flat() {
                    FlatTag::StartGroup(group) => {
                        let kind = match group.mode() {
                            GroupMode::Expand | GroupMode::Propagated => {
                                if let Some(stop) = self.expands() {
                                    return stop;
                                }
                                FrameKind::Expanded
                            }
                            GroupMode::ExpandAlone => FrameKind::Alone,
                            GroupMode::Flat
                            | GroupMode::MeasureFlat
                            | GroupMode::FirstFallback
                            | GroupMode::LastResort
                            | GroupMode::FlatLines => {
                                if let Some(len) = group.computed_len()
                                    && ends_group_at(slice, i, len)
                                {
                                    i += len + 1;
                                    flat.then_group(group, Flat::unpack(group));
                                    continue;
                                }
                                FrameKind::Group(group)
                            }
                        };
                        self.frames.push(Frame { kind, saved: flat, visit, start: i });
                        flat = Flat::EMPTY;
                    }
                    FlatTag::EndGroup => {
                        if let Some(&frame) = self.frames.last()
                            && matches!(
                                frame.kind,
                                FrameKind::Group(_) | FrameKind::Alone | FrameKind::Expanded
                            )
                        {
                            self.frames.pop();
                            let len = (frame.visit == visit).then(|| i - 1 - frame.start);
                            flat = Self::end(frame, flat, len);
                            if self.frames.len() == until {
                                return Walk::Closed;
                            }
                        }
                    }
                    start @ (FlatTag::StartConditional(_) | FlatTag::StartOpaque) => {
                        let kind = match start {
                            FlatTag::StartConditional(PrintMode::Flat) => FrameKind::IfFlat,
                            FlatTag::StartConditional(PrintMode::Expanded) => FrameKind::IfExpanded,
                            _ => FrameKind::Opaque,
                        };
                        self.frames.push(Frame { kind, saved: flat, visit, start: 0 });
                        flat = Flat::EMPTY;
                    }
                    end @ (FlatTag::EndConditional | FlatTag::EndLineSuffix) => {
                        if let Some(&frame) = self.frames.last()
                            && matches!(
                                frame.kind,
                                FrameKind::IfFlat | FrameKind::IfExpanded | FrameKind::Opaque
                            )
                        {
                            self.frames.pop();
                            flat = Self::end(frame, flat, None);
                            // Ends in another slice than it starts:
                            // what skips content left out when flat scans one slice (`end_of_content`),
                            // so no open group gets a summary, through a left-out content that drops this one's too
                            if frame.visit != visit {
                                flat.0 |= UNKNOWN;
                                for frame in &mut self.frames {
                                    frame.saved.0 |= UNKNOWN;
                                }
                            }
                        } else if matches!(end, FlatTag::EndLineSuffix) {
                            // It ends a line suffix outside: not printed as written when flat
                            flat.0 |= UNKNOWN;
                        }
                    }
                    FlatTag::Unsupported => flat.0 |= UNKNOWN,
                    FlatTag::Neutral | FlatTag::IndentIfGroupBreaks(_) => {}
                },
            }
        }
        Walk::End(flat)
    }

    /// Ends `frame`, whose content's summary is `inner`: returns the enclosing content's summary.
    #[inline]
    fn end(frame: Frame<'a>, mut inner: Flat, len: Option<usize>) -> Flat {
        let mut flat = frame.saved;
        match frame.kind {
            FrameKind::Group(group) => {
                if group.fits_last_line() {
                    inner.0 |= UNKNOWN;
                }
                // A group analyzed again, from another slice (a flushed line suffix), gets no length:
                // it loses its summary, and is measured element by element from then on
                group.set_bits(inner.pack(len));
                flat.then_group(group, inner);
            }
            FrameKind::IfFlat | FrameKind::Variant => flat.then(inner),
            FrameKind::IfExpanded => {}
            // Printed expanded
            FrameKind::Alone | FrameKind::Expanded | FrameKind::Opaque => flat.0 |= UNKNOWN,
        }
        flat
    }
}
