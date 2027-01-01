use std::{cell::Cell, num::NonZeroU8};

use crate::GroupId;

use super::PrintMode;

/// A Tag marking the start and end of some content to which some special formatting should be applied.
///
/// Tags always come in pairs of a start and an end tag and the styling defined by this tag
/// will be applied to all elements in between the start/end tags.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Tag {
    /// Indents the content one level deeper, see [crate::builders::indent] for documentation and examples.
    StartIndent,
    EndIndent,

    /// Variant of `Indent` that indents content by a number of spaces. For example, `Align(2)`
    /// indents any content following a line break by an additional two spaces.
    ///
    /// Nesting Aligns has the effect that all except the most inner align are handled as `Indent`.
    StartAlign(Align),
    EndAlign,

    /// Variant of `Align` that starts any content following a line break at the column where the
    /// content starts. See [crate::builders::align_to_column].
    StartAlignToColumn,
    EndAlignToColumn,

    /// Indents the specified number of levels past the line where the content starts,
    /// or aligns with the content's column when it starts that line.
    /// See [crate::builders::indent_from_line].
    StartIndentFromLine(u8),
    EndIndentFromLine,

    /// Prints a string after the indention on every line break inside the content
    /// (Prettier's string `align("> ", doc)`), see [crate::builders::prefix_align] / [crate::builders::space_align].
    StartPrefix(Prefix),
    EndPrefix,

    /// Reduces the indention of the specified content by one level.
    /// Reverse operation of `Indent` and can be used to *undo* an `Align` for nested content.
    StartDedent,
    EndDedent,

    /// Creates a logical group where its content is either consistently printed:
    /// * on a single line: Omitting `LineMode::Soft` line breaks and printing spaces for `LineMode::SoftOrSpace`
    /// * on multiple lines: Printing all line breaks
    ///
    /// See [crate::builders::group] for documentation and examples.
    StartGroup(Group),
    EndGroup,

    /// Allows to specify content that gets printed depending on whatever the enclosing group
    /// is printed on a single line or multiple lines. See [crate::builders::if_group_breaks] for examples.
    StartConditionalContent(Condition),
    EndConditionalContent,

    /// Optimized version of [Tag::StartConditionalContent] for the case where some content
    /// should be indented if the specified group breaks.
    StartIndentIfGroupBreaks(GroupId),
    EndIndentIfGroupBreaks(GroupId),

    /// Concatenates multiple elements together with a given separator printed in either
    /// flat or expanded mode to fill the print width. Expect that the content is a list of alternating
    /// [element, separator] See [crate::Formatter::fill].
    StartFill,
    EndFill,

    /// Entry inside of a [Tag::StartFill]
    StartEntry,
    EndEntry,

    /// Delay the printing of its content until the next line break
    StartLineSuffix,
    EndLineSuffix,

    /// Marks content without affecting its printed layout.
    StartLabelled(LabelId),
    EndLabelled,

    /// Marks the part of a group's content whose width, less a number of columns, orders the
    /// layouts of the group with this id. See [Group::with_tries_layouts].
    StartOrdersLayouts(GroupId, u32),
    EndOrdersLayouts(GroupId),
}

// `Tag` must fit next to the tag of [crate::FormatElement] (see the size assertion in `format_element/mod.rs`),
// so its payloads keep it 4-byte aligned: no `u64` or plain pointer (use `packed(4)` like [Prefix]).
const _: () = assert!(
    size_of::<Tag>() <= 12 && align_of::<Tag>() <= 4,
    "`Tag` exceeds 12 bytes or 4-byte alignment, `FormatElement` would exceed 16 bytes"
);

impl Tag {
    /// Returns `true` if `self` is any start tag.
    pub const fn is_start(&self) -> bool {
        matches!(
            self,
            Tag::StartIndent
                | Tag::StartAlign(_)
                | Tag::StartAlignToColumn
                | Tag::StartIndentFromLine(_)
                | Tag::StartPrefix(_)
                | Tag::StartDedent
                | Tag::StartGroup { .. }
                | Tag::StartConditionalContent(_)
                | Tag::StartIndentIfGroupBreaks(_)
                | Tag::StartFill
                | Tag::StartEntry
                | Tag::StartLineSuffix
                | Tag::StartLabelled(_)
                | Tag::StartOrdersLayouts(..)
        )
    }

    /// Returns `true` if `self` is any end tag.
    pub const fn is_end(&self) -> bool {
        !self.is_start()
    }

    pub const fn kind(&self) -> TagKind {
        use Tag::{
            EndAlign, EndAlignToColumn, EndConditionalContent, EndDedent, EndEntry, EndFill,
            EndGroup, EndIndent, EndIndentFromLine, EndIndentIfGroupBreaks, EndLineSuffix,
            EndPrefix, StartAlign, StartAlignToColumn, StartConditionalContent, StartDedent,
            StartEntry, StartFill, StartGroup, StartIndent, StartIndentFromLine,
            StartIndentIfGroupBreaks, StartLineSuffix, StartPrefix,
        };

        match self {
            StartIndent | EndIndent => TagKind::Indent,
            StartAlign(_) | EndAlign => TagKind::Align,
            StartAlignToColumn | EndAlignToColumn => TagKind::AlignToColumn,
            StartIndentFromLine(_) | EndIndentFromLine => TagKind::IndentFromLine,
            StartPrefix(_) | EndPrefix => TagKind::Prefix,
            StartDedent | EndDedent => TagKind::Dedent,
            StartGroup(_) | EndGroup => TagKind::Group,
            StartConditionalContent(_) | EndConditionalContent => TagKind::ConditionalContent,
            StartIndentIfGroupBreaks(_) | EndIndentIfGroupBreaks(_) => TagKind::IndentIfGroupBreaks,
            StartFill | EndFill => TagKind::Fill,
            StartEntry | EndEntry => TagKind::Entry,
            StartLineSuffix | EndLineSuffix => TagKind::LineSuffix,
            Tag::StartLabelled(_) | Tag::EndLabelled => TagKind::Labelled,
            Tag::StartOrdersLayouts(..) | Tag::EndOrdersLayouts(_) => TagKind::OrdersLayouts,
        }
    }
}

/// The kind of a [Tag].
///
/// Each start end tag pair has its own [tag kind](TagKind).
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum TagKind {
    Indent,
    Align,
    AlignToColumn,
    IndentFromLine,
    Prefix,
    Dedent,
    Group,
    ConditionalContent,
    IndentIfGroupBreaks,
    Fill,
    Entry,
    LineSuffix,
    Labelled,
    OrdersLayouts,
}

#[derive(Debug, Copy, Default, Clone, Eq, PartialEq)]
pub enum GroupMode {
    /// Print group in flat mode.
    #[default]
    Flat,

    /// Keep the group flat when measuring a layout other than a fallback.
    MeasureFlat,

    /// Keep the group flat when measuring a layout other than a fallback, as
    /// [`MeasureFlat`](Self::MeasureFlat) does, but measure the group's own
    /// layout with the fallbacks after it flat, as [`Flat`](Self::Flat) does,
    /// so it breaks before them.
    FirstFallback,

    /// Keep the group flat when measuring any other layout, a fallback included.
    LastResort,

    /// Where the group does not fit on one line, break it only when each of
    /// its lines then fits with the groups inside it flat. Otherwise its
    /// content prints as it would without the group, and the content
    /// conditional on the group prints as in a flat group, so the group writes
    /// its own line breaks, and their indent, conditional on its id.
    FlatLines,

    /// The group should be printed in expanded mode
    Expand,

    /// Expand mode has been propagated from an enclosing group to this group.
    Propagated,

    /// Print the group expanded without expanding the groups around it, for
    /// content that prints only while they are expanded: that of
    /// [`if_group_breaks`](crate::builders::if_group_breaks) for a group they hold.
    ExpandAlone,
}

impl GroupMode {
    pub const fn is_flat(self) -> bool {
        matches!(
            self,
            GroupMode::Flat
                | GroupMode::MeasureFlat
                | GroupMode::FirstFallback
                | GroupMode::LastResort
                | GroupMode::FlatLines
        )
    }

    /// Whether the group expands the groups around it.
    pub const fn expands_parent(self) -> bool {
        matches!(self, GroupMode::Expand | GroupMode::Propagated)
    }

    /// Whether the group breaks only after the breaks its layout is measured with.
    pub const fn is_fallback(self) -> bool {
        matches!(self, GroupMode::MeasureFlat | GroupMode::FirstFallback | GroupMode::LastResort)
    }

    /// Whether the group's layout is measured with the fallbacks after it
    /// broken, so they break before it.
    pub const fn breaks_after_fallbacks(self) -> bool {
        matches!(self, GroupMode::MeasureFlat | GroupMode::LastResort)
    }
}

/// The bit of a [`Group`]'s `bits` that is set when the printer propagates
/// expansion into a group written with a flat mode: its mode is then
/// [`GroupMode::Propagated`].
pub(super) const PROPAGATED: u32 = 1;
/// The bit set with [`PROPAGATED`] for [`Group::line_suffix_expands`].
pub(super) const LINE_SUFFIX_EXPANDS: u32 = 1 << 9;
/// The bit set with [`LINE_SUFFIX_EXPANDS`] for [`Group::only_line_suffixes_expand`].
pub(super) const ONLY_LINE_SUFFIXES_EXPAND: u32 = 1 << 10;

const FITS_ALL_LINES: u8 = 1 << 0;
const FITS_LAST_LINE: u8 = 1 << 1;
const TRIES_LAYOUTS: u8 = 1 << 2;
const NESTS_LAYOUTS: u8 = 1 << 3;
const FIRST_OPERAND: u8 = 1 << 4;
const TRIES_LINE_FIRST: u8 = 1 << 5;
const KEEPS_ORDER: u8 = 1 << 6;

#[derive(Default)]
pub struct Group {
    id: Option<GroupId>,
    /// The mode the group is written with.
    mode: GroupMode,
    /// The flags its `with_` methods set, one bit each.
    flags: u8,
    /// [`PROPAGATED`] and what the printer notes about the group (`format_element/flat.rs`).
    bits: Cell<u32>,
}

/// Keeps the mode only, not the rest of the printer's notes: they describe the content after this start tag,
/// which a clone written into rewritten IR does not share.
/// (A mode the analysis propagated stays, as it did when a pre-print walk propagated it.)
impl Clone for Group {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            mode: self.mode,
            flags: self.flags,
            bits: Cell::new(self.bits.get() & PROPAGATED),
        }
    }
}

/// By id, mode and flags: the printer's notes are a cache.
impl PartialEq for Group {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.mode() == other.mode() && self.flags == other.flags
    }
}

impl Eq for Group {}

#[expect(
    clippy::missing_fields_in_debug,
    reason = "the printer's notes are a cache, as for `PartialEq`"
)]
impl std::fmt::Debug for Group {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Group")
            .field("id", &self.id)
            .field("mode", &Cell::new(self.mode()))
            .field("fits_all_lines", &self.fits_all_lines())
            .field("fits_last_line", &self.fits_last_line())
            .field("tries_layouts", &self.tries_layouts())
            .field("nests_layouts", &self.nests_layouts())
            .field("tries_line_first", &self.tries_line_first())
            .field("keeps_order", &self.keeps_order())
            .field("first_operand", &self.first_operand())
            .finish()
    }
}

impl Group {
    pub fn new() -> Self {
        Self { id: None, mode: GroupMode::Flat, flags: 0, bits: Cell::new(0) }
    }

    #[must_use]
    fn with_flag(mut self, flag: u8, value: bool) -> Self {
        if value {
            self.flags |= flag;
        } else {
            self.flags &= !flag;
        }
        self
    }

    /// Print the group flat only when every line of its flat content fits,
    /// rather than only the first. Its own hard line breaks do not expand it.
    #[must_use]
    pub fn with_fits_all_lines(self, fits_all_lines: bool) -> Self {
        self.with_flag(FITS_ALL_LINES, fits_all_lines)
    }

    pub fn fits_all_lines(&self) -> bool {
        self.flags & FITS_ALL_LINES != 0
    }

    /// Measured expanded, the group fits only when its last line fits too.
    /// The lines between its first and last are not measured, except the last
    /// line of another such group inside it.
    #[must_use]
    pub fn with_fits_last_line(self, fits_last_line: bool) -> Self {
        self.with_flag(FITS_LAST_LINE, fits_last_line)
    }

    pub fn fits_last_line(&self) -> bool {
        self.flags & FITS_LAST_LINE != 0
    }

    /// The group holds the line breaks before the content of the
    /// [`IndentIfGroupBreaks`](Tag::StartIndentIfGroupBreaks) with its id, and
    /// is flat or broken by the first of these layouts that fits:
    ///
    /// 1. The content on one line, after the group flat.
    /// 2. The same after the group broken. Where the part of the content that
    ///    [orders the layouts](Tag::StartOrdersLayouts) is wider than the line
    ///    before the group, from the end of its indention, this layout comes
    ///    after the next one, unless the group is expanded or
    ///    [keeps the order](Self::with_keeps_order).
    /// 3. The content's first line, with its [first operands](Self::with_first_operand)
    ///    flat, after the group flat.
    /// 4. The same after the group broken.
    /// 5. The content's first line, with its first operands broken too, after the group flat.
    ///
    /// Otherwise the group breaks.
    #[must_use]
    pub fn with_tries_layouts(self, tries_layouts: bool) -> Self {
        self.with_flag(TRIES_LAYOUTS, tries_layouts)
    }

    pub fn tries_layouts(&self) -> bool {
        self.flags & TRIES_LAYOUTS != 0
    }

    /// The group [tries layouts](Self::with_tries_layouts) for the first group
    /// in its content that tries layouts too, the nested group. Each layout of
    /// the nested group is measured after this group flat and then broken, with
    /// the first operands before the nested group on one line. An expanded
    /// nested group takes only the layouts that break it. The nested group's
    /// last layout, broken, is measured to its line break. Where none fits,
    /// this group is flat when the content's first line, with its first
    /// operands broken, fits after it, and otherwise breaks.
    #[must_use]
    pub fn with_nests_layouts(self, nests_layouts: bool) -> Self {
        self.with_flag(NESTS_LAYOUTS, nests_layouts)
    }

    pub fn nests_layouts(&self) -> bool {
        self.flags & NESTS_LAYOUTS != 0
    }

    /// The group, which [nests layouts](Self::with_nests_layouts), tries the
    /// nested group's second and third layouts, in the nested group's order,
    /// after this group flat before it tries any other.
    #[must_use]
    pub fn with_tries_line_first(self, tries_line_first: bool) -> Self {
        self.with_flag(TRIES_LINE_FIRST, tries_line_first)
    }

    pub fn tries_line_first(&self) -> bool {
        self.flags & TRIES_LINE_FIRST != 0
    }

    /// The group [tries its layouts](Self::with_tries_layouts) in their order,
    /// whatever the width of the content that orders them.
    #[must_use]
    pub fn with_keeps_order(self, keeps_order: bool) -> Self {
        self.with_flag(KEEPS_ORDER, keeps_order)
    }

    pub fn keeps_order(&self) -> bool {
        self.flags & KEEPS_ORDER != 0
    }

    /// Measured flat in the layouts that keep a content's first operands on
    /// one line; see [`Self::with_tries_layouts`].
    #[must_use]
    pub fn with_first_operand(self, first_operand: bool) -> Self {
        self.with_flag(FIRST_OPERAND, first_operand)
    }

    pub fn first_operand(&self) -> bool {
        self.flags & FIRST_OPERAND != 0
    }

    #[must_use]
    pub fn with_id(mut self, id: Option<GroupId>) -> Self {
        self.id = id;
        self
    }

    #[must_use]
    pub fn with_mode(mut self, mode: GroupMode) -> Self {
        self.mode = mode;
        self.bits = Cell::new(0);
        self
    }

    #[inline]
    pub fn mode(&self) -> GroupMode {
        if self.bits.get() & PROPAGATED == 0 { self.mode } else { GroupMode::Propagated }
    }

    /// Whether the first element that expands the group is a line suffix
    /// written directly in it, such as a `//` comment after its content. The
    /// content before the suffix prints flat where it fits.
    pub(crate) fn line_suffix_expands(&self) -> bool {
        self.bits.get() & LINE_SUFFIX_EXPANDS != 0
    }

    /// Whether the group [expands at a line suffix](Self::line_suffix_expands)
    /// and would not expand without its line suffixes.
    pub(crate) fn only_line_suffixes_expand(&self) -> bool {
        self.bits.get() & ONLY_LINE_SUFFIXES_EXPAND != 0
    }

    #[inline]
    pub(crate) fn bits(&self) -> u32 {
        self.bits.get()
    }

    #[inline]
    pub(crate) fn set_bits(&self, bits: u32) {
        self.bits.set(bits);
    }

    pub fn id(&self) -> Option<GroupId> {
        self.id
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Condition {
    /// * Flat -> Omitted if the enclosing group is a multiline group, printed for groups fitting on a single line
    /// * Multiline -> Omitted if the enclosing group fits on a single line, printed if the group breaks over multiple lines.
    pub(crate) mode: PrintMode,

    /// The id of the group for which it should check if it breaks or not. The group must appear in the document
    /// before the conditional group (but doesn't have to be in the ancestor chain).
    pub(crate) group_id: Option<GroupId>,
}

impl Condition {
    pub fn new(mode: PrintMode) -> Self {
        Self { mode, group_id: None }
    }

    #[must_use]
    pub fn with_group_id(mut self, id: Option<GroupId>) -> Self {
        self.group_id = id;
        self
    }

    pub fn mode(&self) -> PrintMode {
        self.mode
    }

    pub fn group_id(&self) -> Option<GroupId> {
        self.group_id
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Align(pub(crate) NonZeroU8);

impl Align {
    pub fn new(count: NonZeroU8) -> Self {
        Self(count)
    }

    pub fn count(&self) -> NonZeroU8 {
        self.0
    }
}

/// The string a [Tag::StartPrefix] prints after the indention on every new line.
///
/// Prefixes are syntax tokens (`" * "`, `"/// "`) or syntax columns ([Self::spaces]), so `'static`;
/// the double reference keeps the payload one pointer wide, and `packed(4)` keeps [Tag] 4-byte aligned
/// (see the size assertion next to [Tag]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C, packed(4))]
pub struct Prefix(pub(crate) &'static &'static str);

/// The widest single space prefix, wider runs chain several (see [Prefix::spaces]).
const MAX_SPACES: usize = 32;

/// `SPACE_RUNS[n]` is `n` spaces, the `'static` storage [Prefix::spaces] points into.
static SPACE_RUNS: [&str; MAX_SPACES + 1] = {
    const SPACES: &str = "                                ";
    let mut runs = [""; MAX_SPACES + 1];
    let mut n = 0;
    while n <= MAX_SPACES {
        runs[n] = SPACES.split_at(n).0;
        n += 1;
    }
    runs
};

impl Prefix {
    /// A visible token prefix (`" * "`); spaces alone are [Self::spaces].
    pub fn new(text: &'static &'static str) -> Self {
        debug_assert!(
            !text.trim().is_empty() && !text.contains(['\n', '\t']),
            "a prefix is a visible token on its line (spaces alone are `Prefix::spaces`)"
        );
        Self(text)
    }

    /// `n` spaces that stay spaces under tabs, unlike an `align` (Prettier's string align `" ".repeat(n)`),
    /// as the prefixes to nest, outermost first (none for `0`).
    pub fn spaces(n: usize) -> impl ExactSizeIterator<Item = Self> {
        (0..n.div_ceil(MAX_SPACES))
            .map(move |i| Self(&SPACE_RUNS[(n - i * MAX_SPACES).min(MAX_SPACES)]))
    }

    /// Whether this is a [Self::spaces] prefix, which a blank line trims entirely.
    pub fn is_spaces(self) -> bool {
        self.0.bytes().all(|b| b == b' ')
    }

    pub fn text(self) -> &'static str {
        self.0
    }
}

/// Identifies a label applied via [crate::builders::labelled].
///
/// Debug names live in a side table so IR elements have the same layout in every build.
#[derive(Eq, PartialEq, Copy, Clone)]
pub struct LabelId {
    value: u32,
}

impl std::fmt::Debug for LabelId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        #[cfg(debug_assertions)]
        if let Some(name) = debug_names::lookup(self.value) {
            return f.write_str(name);
        }
        write!(f, "#{}", self.value)
    }
}

impl LabelId {
    #[expect(clippy::needless_pass_by_value)]
    pub fn of<T: Label>(label: T) -> Self {
        let value = label.id();
        #[cfg(debug_assertions)]
        debug_names::record(value, label.debug_name());
        Self { value }
    }
}

#[cfg(debug_assertions)]
mod debug_names {
    use std::sync::Mutex;

    /// Labels are few, so a linear scan suffices.
    static NAMES: Mutex<Vec<(u32, &'static str)>> = Mutex::new(Vec::new());

    pub(super) fn record(value: u32, name: &'static str) {
        let mut names = NAMES.lock().unwrap();
        if let Some((_, existing_name)) = names.iter().find(|(existing, _)| *existing == value) {
            assert_eq!(
                *existing_name, name,
                "Two labels with different names have the same value ({value})"
            );
        } else {
            names.push((value, name));
        }
    }

    pub(super) fn lookup(value: u32) -> Option<&'static str> {
        NAMES
            .lock()
            .unwrap()
            .iter()
            .find_map(|&(existing, name)| (existing == value).then_some(name))
    }
}

/// Defines a language formatter's labels.
pub trait Label {
    /// Returns the `u32` uniquely identifying this specific label.
    fn id(&self) -> u32;

    /// Returns the name of the label that is shown in debug builds.
    fn debug_name(&self) -> &'static str;
}
