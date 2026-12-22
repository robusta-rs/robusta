//! Language-agnostic builders for constructing the formatter IR.
//!
//! These builders are generic over the format context type `C`, so they can be
//! reused by every language-specific formatter (JS/TS, CSS, JSON, ...).

use std::num::NonZeroU8;

use robusta_allocator::Vec as ArenaVec;

use crate::{
    Argument, Arguments, Format, FormatContext, FormatElement, FormatOptions, Formatter, GroupId,
    LabelId,
    format_element::{
        LineMode, PrintMode, TextWidth, ThinStr,
        tag::{self, Condition, DedentMode, GroupMode, Tag},
    },
};

use Tag::{
    EndAlign, EndAlignToColumn, EndConditionalContent, EndDedent, EndEntry, EndFill, EndGroup,
    EndIndent, EndIndentFromLine, EndIndentIfGroupBreaks, EndLineSuffix, EndPrefix, StartAlign,
    StartAlignToColumn, StartConditionalContent, StartDedent, StartEntry, StartFill, StartGroup,
    StartIndent, StartIndentFromLine, StartIndentIfGroupBreaks, StartLineSuffix, StartPrefix,
};

// ---------------------------------------------------------------------------
// Line
// ---------------------------------------------------------------------------

/// A line break that only gets printed if the enclosing `Group` doesn't fit on a single line.
#[inline]
pub const fn soft_line_break() -> Line {
    Line::new(LineMode::Soft)
}

/// A forced line break that is always printed.
#[inline]
pub const fn hard_line_break() -> Line {
    Line::new(LineMode::Hard)
}

/// A forced empty line.
#[inline]
pub const fn empty_line() -> Line {
    Line::new(LineMode::Empty)
}

/// A line break if the enclosing `Group` doesn't fit on a single line, a space otherwise.
#[inline]
pub const fn soft_line_break_or_space() -> Line {
    Line::new(LineMode::SoftOrSpace)
}

/// Exactly `count` line breaks (`count >= 1`), exempt from the printer's newline collapsing.
///
/// For blank runs inside verbatim values (text blocks),
/// where the number of line breaks IS the value and must not be normalized.
/// From a mid-line position the first break ends the current line, leaving `count - 1` blank lines;
/// from the start of a line all `count` breaks become blank lines.
///
/// Unlike [hard_line_break]:
/// - the breaks always print, regardless of the current line or a preceding blank line
/// - consecutive calls accumulate, nothing is collapsed or capped
///
/// The blank lines themselves carry no indention;
/// the NEXT line starts at the current indention (same re-arming as [hard_line_break]).
///
/// # Panics
/// When `count == 0` or `count > u32::MAX`.
/// Both are unreachable from source-derived callers: a source of N bytes cannot hold more than N line breaks,
/// and sources are capped at `u32::MAX` by `robusta_span::Span`.
#[inline]
pub fn exact_line_breaks(count: usize) -> Line {
    let count = u32::try_from(count).expect("line break count must fit in u32");
    let count = std::num::NonZeroU32::new(count).expect("line break count must be >= 1");
    Line::new(LineMode::ExactLineBreaks(count))
}

/// A forced line break that starts the next line at the marked root indention (Prettier's `literalline`).
///
/// Unlike [hard_line_break]:
/// - pending whitespace on the current line materializes as-is (never dropped)
/// - the newline always prints, even on an empty line
/// - the next line starts at the [mark_as_root] indention (column 0 when unmarked)
///   instead of the current indention
///
/// Used for verbatim multi-line content whose line structure is built element by element
/// (e.g. YAML block scalars). For verbatim content held as ONE string,
/// a multiline [text] already prints its embedded newlines with these semantics.
///
/// Known divergence from Prettier:
/// a [hard_line_break] directly after a literal line is absorbed by
/// the printer's "only print a newline if the line isn't already empty" rule
/// (the root indention stays pending until content claims it, so the line counts as empty).
/// Use [empty_line] when the extra structural newline is required, it prints exactly one newline in this state.
#[inline]
pub const fn literal_line_break() -> Line {
    Line::new(LineMode::Literal)
}

#[derive(Copy, Clone, Eq, PartialEq)]
pub struct Line {
    mode: LineMode,
}

impl Line {
    const fn new(mode: LineMode) -> Self {
        Self { mode }
    }

    /// Prints as a line break but does NOT force enclosing groups to expand
    /// (Prettier's `hardlineWithoutBreakParent`);
    /// pair with an explicit [expand_parent] where propagation IS wanted.
    ///
    /// The primitive for a line break inside conditional content
    /// (see the [if_group_breaks] docs) and for layouts
    /// that break lines without expanding the surrounding structure.
    ///
    /// Must only be called on [hard_line_break] (debug-asserted).
    #[must_use]
    pub const fn without_expand_parent(mut self) -> Self {
        match self.mode {
            LineMode::Hard => self.mode = LineMode::HardWithoutExpand,
            _ => debug_assert!(false, "without_expand_parent is only valid on hard_line_break()"),
        }
        self
    }
}

impl<C> Format<'_, C> for Line {
    fn fmt(&self, f: &mut Formatter<'_, '_, C>) {
        f.write_element(FormatElement::Line(self.mode));
    }
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Line").field(&self.mode).finish()
    }
}

// ---------------------------------------------------------------------------
// FormatWith / FormatOnce — closure adapters
// ---------------------------------------------------------------------------
//
// These adapters live here so every language-specific formatter (JS/TS, JSON,
// CSS, ...) shares one definition and one `Format` impl. Each language exposes
// its own context-bound `format_with` / `format_once` wrapper around
// [`FormatWith::new`] / [`FormatOnce::new`] so closures can have their context
// inferred (a fully-generic constructor here would force every call site to
// annotate its closure parameter with the context type).

/// Adapter implementing [`Format`] for a closure. The closure is invoked every
/// time the value is formatted, so it must be re-entrant.
#[derive(Copy, Clone)]
pub struct FormatWith<T> {
    formatter: T,
}

impl<T> FormatWith<T> {
    /// Wraps `formatter` in a [`FormatWith`]. Typically called by a
    /// language-specific `format_with` helper that pins down the context type.
    #[inline]
    pub const fn new(formatter: T) -> Self {
        Self { formatter }
    }
}

impl<'ast, C, T> Format<'ast, C> for FormatWith<T>
where
    T: Fn(&mut Formatter<'_, 'ast, C>),
{
    #[inline(always)]
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        (self.formatter)(f);
    }
}

impl<T> std::fmt::Debug for FormatWith<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("FormatWith").field(&"{{formatter}}").finish()
    }
}

/// Like [`FormatWith`] but consumes the closure on first format. Useful when the
/// closure can't be re-entered (e.g. it captures-by-move).
pub struct FormatOnce<T> {
    formatter: std::cell::Cell<Option<T>>,
}

impl<T> FormatOnce<T> {
    /// Wraps `formatter` in a [`FormatOnce`].
    #[inline]
    pub const fn new(formatter: T) -> Self {
        Self { formatter: std::cell::Cell::new(Some(formatter)) }
    }
}

impl<'ast, C, T> Format<'ast, C> for FormatOnce<T>
where
    T: FnOnce(&mut Formatter<'_, 'ast, C>),
{
    #[inline(always)]
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        let formatter = self.formatter.take().expect(
            "Tried to format a `FormatOnce` at least twice. \
             This is not allowed. Use `FormatWith` for re-entrant closures.",
        );
        (formatter)(f);
    }
}

impl<T> std::fmt::Debug for FormatOnce<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("FormatOnce").field(&"{{formatter}}").finish()
    }
}

// ---------------------------------------------------------------------------
// Token
// ---------------------------------------------------------------------------

/// Creates a [`FormatElement::Token`] that gets written as is to the output.
///
/// # SAFETY
///
/// This function is safe to use only if the provided text contains no line breaks, tab characters,
/// or other non-ASCII characters.
#[inline]
pub fn token(text: &'static str) -> Token {
    debug_assert_token_ascii_only_and_no_linebreaks(text);
    Token { text: ThinStr::new(text) }
}

fn debug_assert_token_ascii_only_and_no_linebreaks(text: &str) {
    debug_assert!(
        text.as_bytes().iter().all(|&c| c.is_ascii() && !matches!(c, b'\r' | b'\n' | b'\t')),
        "`FormatElement::Token` can only contain ASCII characters without line breaks or tab characters. Found invalid content: '{text}'"
    );
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct Token {
    text: ThinStr<'static>,
}

impl<C> Format<'_, C> for Token {
    #[inline]
    fn fmt(&self, f: &mut Formatter<'_, '_, C>) {
        f.write_element(FormatElement::Token { text: self.text });
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::write!(f, "Token({})", self.text.as_str())
    }
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

/// Creates a text from a dynamic string and a range of the input source
pub fn text(text: &str) -> Text<'_> {
    debug_assert_no_cr_line_break(text);
    Text { text, width: None, expand_parent: true }
}

/// Creates a text from a dynamic string that contains no whitespace characters
pub fn text_without_whitespace(text: &str) -> Text<'_> {
    debug_assert!(
        text.as_bytes().iter().all(|&b| !b.is_ascii_whitespace()),
        "The content '{text}' contains whitespace characters but text must not contain any whitespace characters."
    );
    Text { text, width: Some(TextWidth::from_non_whitespace_str(text)), expand_parent: true }
}

#[derive(Eq, PartialEq)]
pub struct Text<'a> {
    #[expect(clippy::struct_field_names)] // Keep the name the same as it is in the original source
    text: &'a str,
    width: Option<TextWidth>,
    expand_parent: bool,
}

impl Text<'_> {
    /// Prints embedded newlines literally but does NOT force enclosing groups to expand
    /// (Prettier's `replaceEndOfLine(..., literallineWithoutBreakParent)`).
    ///
    /// Fits measurement still only counts the first line, and each newline resets the line width.
    #[must_use]
    pub fn without_expand_parent(mut self) -> Self {
        self.expand_parent = false;
        self
    }
}

impl<'a, C> Format<'a, C> for Text<'a>
where
    C: FormatContext,
{
    #[inline]
    fn fmt(&self, f: &mut Formatter<'_, 'a, C>) {
        let width = self
            .width
            .unwrap_or_else(|| TextWidth::from_text(self.text, f.options().indent_width()));
        let width = if self.expand_parent { width } else { width.without_expand_parent() };
        f.write_element(FormatElement::Text { text: ThinStr::new(self.text), width });
    }
}

impl std::fmt::Debug for Text<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::write!(f, "Text({})", self.text)
    }
}

/// Debug assert that the given text contains no `\r` line terminator characters.
//
// `#[inline(always)]` because this is a no-op in release mode
#[inline(always)]
#[expect(clippy::inline_always)]
#[track_caller]
fn debug_assert_no_cr_line_break(text: &str) {
    debug_assert!(
        !text.contains('\r'),
        "The content `{text}` contains an unsupported `\\r` line terminator character but text must only use line feeds `\\n` as line separator. Use `\\n` instead of `\\r` and `\\r\\n` to insert a line break in strings."
    );
}

// ---------------------------------------------------------------------------
// Space / maybe_space
// ---------------------------------------------------------------------------

/// Inserts a single space.
#[inline]
pub const fn space() -> Space {
    Space
}

/// Optionally inserts a single space if the given condition is true.
#[inline]
pub fn maybe_space(should_insert: bool) -> Option<Space> {
    if should_insert { Some(Space) } else { None }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct Space;

impl<C> Format<'_, C> for Space {
    fn fmt(&self, f: &mut Formatter<'_, '_, C>) {
        f.write_element(FormatElement::Space);
    }
}

// ---------------------------------------------------------------------------
// LineSuffix
// ---------------------------------------------------------------------------

/// Pushes some content to the end of the current line.
#[inline]
pub fn line_suffix<'a, 'ast, C, Content>(inner: &'a Content) -> LineSuffix<'a, 'ast, C>
where
    Content: Format<'ast, C>,
{
    LineSuffix { content: Argument::new(inner) }
}

#[derive(Copy, Clone)]
pub struct LineSuffix<'a, 'ast, C> {
    content: Argument<'a, 'ast, C>,
}

impl<'ast, C> Format<'ast, C> for LineSuffix<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartLineSuffix));
        Arguments::from(&self.content).fmt(f);
        f.write_element(FormatElement::Tag(EndLineSuffix));
    }
}

impl<C> std::fmt::Debug for LineSuffix<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("LineSuffix").field(&"{{content}}").finish()
    }
}

// ---------------------------------------------------------------------------
// LineIndent
// ---------------------------------------------------------------------------

/// Writes the indention a line starting here would take, without starting one.
///
/// For a line that begins partway along a printed line, such as one after a
/// line break that a text spells with escapes, so that it lines up with the
/// lines the printer starts.
pub const fn line_indent() -> LineIndent {
    LineIndent
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct LineIndent;

impl<C> Format<'_, C> for LineIndent {
    fn fmt(&self, f: &mut Formatter<'_, '_, C>) {
        f.write_element(FormatElement::LineIndent);
    }
}

// ---------------------------------------------------------------------------
// LineSuffixBoundary
// ---------------------------------------------------------------------------

/// Inserts a boundary for line suffixes.
pub const fn line_suffix_boundary() -> LineSuffixBoundary {
    LineSuffixBoundary
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct LineSuffixBoundary;

impl<C> Format<'_, C> for LineSuffixBoundary {
    fn fmt(&self, f: &mut Formatter<'_, '_, C>) {
        f.write_element(FormatElement::LineSuffixBoundary);
    }
}

/// Marks some content with a label.
#[inline]
pub fn labelled<'a, 'ast, C, Content>(
    label_id: LabelId,
    content: &'a Content,
) -> FormatLabelled<'a, 'ast, C>
where
    Content: Format<'ast, C>,
{
    FormatLabelled { label_id, content: Argument::new(content) }
}

#[derive(Copy, Clone)]
pub struct FormatLabelled<'a, 'ast, C> {
    label_id: LabelId,
    content: Argument<'a, 'ast, C>,
}

impl<'ast, C> Format<'ast, C> for FormatLabelled<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(Tag::StartLabelled(self.label_id)));
        Arguments::from(&self.content).fmt(f);
        f.write_element(FormatElement::Tag(Tag::EndLabelled));
    }
}

impl<C> std::fmt::Debug for FormatLabelled<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Label").field(&self.label_id).field(&"{{content}}").finish()
    }
}

/// Marks the part of a content whose width, less `uncounted` columns, orders the layouts of the
/// group `group_id`, which [tries layouts](Group::tries_layouts) for that content.
#[inline]
pub fn orders_layouts<'a, 'ast, C, Content>(
    group_id: GroupId,
    uncounted: u32,
    content: &'a Content,
) -> OrdersLayouts<'a, 'ast, C>
where
    Content: Format<'ast, C>,
{
    OrdersLayouts { group_id, uncounted, content: Argument::new(content) }
}

#[derive(Copy, Clone)]
pub struct OrdersLayouts<'a, 'ast, C> {
    group_id: GroupId,
    uncounted: u32,
    content: Argument<'a, 'ast, C>,
}

impl<'ast, C> Format<'ast, C> for OrdersLayouts<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(Tag::StartOrdersLayouts(self.group_id, self.uncounted)));
        Arguments::from(&self.content).fmt(f);
        f.write_element(FormatElement::Tag(Tag::EndOrdersLayouts(self.group_id)));
    }
}

// ---------------------------------------------------------------------------
// Indent
// ---------------------------------------------------------------------------

/// Adds a level of indentation to the given content.
#[inline]
pub fn indent<'a, 'ast, C, Content>(content: &'a Content) -> Indent<'a, 'ast, C>
where
    Content: Format<'ast, C>,
{
    Indent { content: Argument::new(content) }
}

#[derive(Copy, Clone)]
pub struct Indent<'a, 'ast, C> {
    content: Argument<'a, 'ast, C>,
}

impl<'ast, C> Format<'ast, C> for Indent<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartIndent));

        let elements_length = f.elements().len();

        Arguments::from(&self.content).fmt(f);

        // Content of only soft line breaks produces nothing once they are removed.
        debug_assert!(
            f.soft_lines.is_some() || elements_length != f.elements().len(),
            "Indent's content must produce at least one element"
        );

        f.write_element(FormatElement::Tag(EndIndent));
    }
}

impl<C> std::fmt::Debug for Indent<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Indent").field(&"{{content}}").finish()
    }
}

// ---------------------------------------------------------------------------
// Dedent
// ---------------------------------------------------------------------------

/// Reduces the indentation for the given content.
#[inline]
pub fn dedent<'ast, C, Content>(content: &Content) -> Dedent<'_, 'ast, C>
where
    Content: Format<'ast, C>,
{
    Dedent { content: Argument::new(content), mode: DedentMode::Level }
}

/// Resets the indention so that the content prints at the [mark_as_root] indention,
/// or at the start of the line when no `mark_as_root` is active (Prettier's `dedentToRoot`).
#[inline]
pub fn dedent_to_root<'ast, C, Content>(content: &Content) -> Dedent<'_, 'ast, C>
where
    Content: Format<'ast, C>,
{
    Dedent { content: Argument::new(content), mode: DedentMode::Root }
}

/// Marks the current indention as the root that [literal_line_break] and [dedent_to_root]
/// inside `content` return to (Prettier's `markAsRoot`).
///
/// Without an enclosing `mark_as_root`, the root is column 0.
/// e.g. YAML block scalars wrap each line boundary in `mark_as_root(&literal_line_break())`
/// so continuation lines keep the block's base indention.
#[inline]
pub fn mark_as_root<'ast, C, Content>(content: &Content) -> MarkAsRoot<'_, 'ast, C>
where
    Content: Format<'ast, C>,
{
    MarkAsRoot { content: Argument::new(content) }
}

#[derive(Copy, Clone)]
pub struct MarkAsRoot<'a, 'ast, C> {
    content: Argument<'a, 'ast, C>,
}

impl<'ast, C> Format<'ast, C> for MarkAsRoot<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(Tag::StartMarkAsRoot));
        Arguments::from(&self.content).fmt(f);
        f.write_element(FormatElement::Tag(Tag::EndMarkAsRoot));
    }
}

impl<C> std::fmt::Debug for MarkAsRoot<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("MarkAsRoot").field(&"{{content}}").finish()
    }
}

#[derive(Copy, Clone)]
pub struct Dedent<'a, 'ast, C> {
    content: Argument<'a, 'ast, C>,
    mode: DedentMode,
}

impl<'ast, C> Format<'ast, C> for Dedent<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartDedent(self.mode)));
        Arguments::from(&self.content).fmt(f);
        f.write_element(FormatElement::Tag(EndDedent(self.mode)));
    }
}

impl<C> std::fmt::Debug for Dedent<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Dedent").field(&"{{content}}").finish()
    }
}

// ---------------------------------------------------------------------------
// Align
// ---------------------------------------------------------------------------

/// Aligns its content by indenting the content by `count` spaces.
///
/// # Panics
///
/// Panics if `count` is `0`.
pub fn align<'ast, C, Content>(count: u8, content: &Content) -> Align<'_, 'ast, C>
where
    Content: Format<'ast, C>,
{
    Align {
        count: NonZeroU8::new(count).expect("Alignment count must be a non-zero number."),
        content: Argument::new(content),
    }
}

#[derive(Copy, Clone)]
pub struct Align<'a, 'ast, C> {
    count: NonZeroU8,
    content: Argument<'a, 'ast, C>,
}

impl<'ast, C> Format<'ast, C> for Align<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartAlign(tag::Align(self.count))));
        Arguments::from(&self.content).fmt(f);
        f.write_element(FormatElement::Tag(EndAlign));
    }
}

impl<C> std::fmt::Debug for Align<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Align")
            .field("count", &self.count)
            .field("content", &"{{content}}")
            .finish()
    }
}

/// Starts each line of `content` after a line break at the column where `content` starts.
///
/// The printer resolves the column, so the alignment follows whatever precedes `content` on its
/// line. The starting line's indent levels are kept, so tab indentation stays tabs,
/// and the rest of the column is spaces that stay spaces under tabs:
/// an `indent` or `align` inside adds to the right of them, as inside [prefix_align].
pub fn align_to_column<'ast, C, Content>(content: &Content) -> AlignToColumn<'_, 'ast, C>
where
    Content: Format<'ast, C>,
{
    AlignToColumn { content: Argument::new(content) }
}

#[derive(Copy, Clone)]
pub struct AlignToColumn<'a, 'ast, C> {
    content: Argument<'a, 'ast, C>,
}

impl<'ast, C> Format<'ast, C> for AlignToColumn<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartAlignToColumn));
        Arguments::from(&self.content).fmt(f);
        f.write_element(FormatElement::Tag(EndAlignToColumn));
    }
}

impl<C> std::fmt::Debug for AlignToColumn<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("AlignToColumn").field(&"{{content}}").finish()
    }
}

/// Indents each line of `content` after a line break one level deeper than the line where
/// `content` starts, or to the column where `content` starts when it starts that line.
///
/// The printer resolves the indention, so it follows the line `content` lands on: the same
/// content indents one level past `x = ` but lines up under itself after a break before it.
pub fn indent_from_line<'ast, C, Content>(content: &Content) -> IndentFromLine<'_, 'ast, C>
where
    Content: Format<'ast, C>,
{
    IndentFromLine { content: Argument::new(content), levels: 1 }
}

#[derive(Copy, Clone)]
pub struct IndentFromLine<'a, 'ast, C> {
    content: Argument<'a, 'ast, C>,
    levels: u8,
}

impl<C> IndentFromLine<'_, '_, C> {
    /// Set the indent past the line when the content follows another token.
    #[must_use]
    pub fn with_levels(mut self, levels: u8) -> Self {
        self.levels = levels;
        self
    }
}

impl<'ast, C> Format<'ast, C> for IndentFromLine<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartIndentFromLine(self.levels)));
        Arguments::from(&self.content).fmt(f);
        f.write_element(FormatElement::Tag(EndIndentFromLine));
    }
}

impl<C> std::fmt::Debug for IndentFromLine<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IndentFromLine")
            .field("levels", &self.levels)
            .field("content", &"{{content}}")
            .finish()
    }
}

// ---------------------------------------------------------------------------
// PrefixAlign
// ---------------------------------------------------------------------------

/// Prints `prefix` after the indention on every line break inside `content`.
///
/// Prettier's `align(" * ", doc)`: a Javadoc comment's ` * ` or `/// `.
/// `prefix_align(&" * ", &body)`: see [tag::Prefix] for the double reference.
///
/// Like [indent], this applies to the line breaks taken inside `content`:
/// a break as the last element puts the prefix before whatever follows the tag,
/// and the break that ends the prefixed lines has to sit outside the tag.
/// Inside the prefix, `indent` / `align` add to the right of it,
/// so `prefix_align(&" * ", &align(2, ..))` prints ` *   x`
/// while `align(2, &prefix_align(&" * ", ..))` prints `   * x`.
/// A blank line inside prints the prefixes with the last one's trailing whitespace trimmed (` *`).
pub fn prefix_align<'a, 'ast, C, Content>(
    prefix: &'static &'static str,
    content: &'a Content,
) -> PrefixAlign<'a, 'ast, C>
where
    Content: Format<'ast, C>,
{
    PrefixAlign { prefix: tag::Prefix::new(prefix), content: Argument::new(content) }
}

#[derive(Copy, Clone)]
pub struct PrefixAlign<'a, 'ast, C> {
    prefix: tag::Prefix,
    content: Argument<'a, 'ast, C>,
}

impl<'ast, C> Format<'ast, C> for PrefixAlign<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartPrefix(self.prefix)));
        Arguments::from(&self.content).fmt(f);
        f.write_element(FormatElement::Tag(EndPrefix));
    }
}

impl<C> std::fmt::Debug for PrefixAlign<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrefixAlign")
            .field("prefix", &self.prefix)
            .field("content", &"{{content}}")
            .finish()
    }
}

// ---------------------------------------------------------------------------
// BlockIndent
// ---------------------------------------------------------------------------

/// Inserts a hard line break before and after the content and increases the indention level by one.
#[inline]
pub fn block_indent<'ast, C>(content: &impl Format<'ast, C>) -> BlockIndent<'_, 'ast, C> {
    BlockIndent { content: Argument::new(content), mode: IndentMode::Block }
}

/// Indents the content by inserting a line break before and after the content and increasing
/// the indention level for the content by one if the enclosing group doesn't fit on a single line.
#[inline]
pub fn soft_block_indent<'ast, C>(content: &impl Format<'ast, C>) -> BlockIndent<'_, 'ast, C> {
    BlockIndent { content: Argument::new(content), mode: IndentMode::Soft }
}

/// Conditionally adds spaces around the content if its enclosing group fits within a single line.
pub fn soft_block_indent_with_maybe_space<'ast, C>(
    content: &impl Format<'ast, C>,
    should_add_space: bool,
) -> BlockIndent<'_, 'ast, C> {
    if should_add_space { soft_space_or_block_indent(content) } else { soft_block_indent(content) }
}

/// If the enclosing `Group` doesn't fit on a single line, inserts a line break and indent.
/// Otherwise, just inserts a space.
#[inline]
pub fn soft_line_indent_or_space<'ast, C>(
    content: &impl Format<'ast, C>,
) -> BlockIndent<'_, 'ast, C> {
    BlockIndent { content: Argument::new(content), mode: IndentMode::SoftLineOrSpace }
}

/// Adds spaces around the content if its enclosing group fits on a line, otherwise indents the content and separates it by line breaks.
pub fn soft_space_or_block_indent<'ast, C>(
    content: &impl Format<'ast, C>,
) -> BlockIndent<'_, 'ast, C> {
    BlockIndent { content: Argument::new(content), mode: IndentMode::SoftSpace }
}

#[derive(Copy, Clone)]
pub struct BlockIndent<'fmt, 'ast, C> {
    content: Argument<'fmt, 'ast, C>,
    mode: IndentMode,
}

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
enum IndentMode {
    Soft,
    Block,
    SoftSpace,
    SoftLineOrSpace,
}

impl<'ast, C> Format<'ast, C> for BlockIndent<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartIndent));

        match self.mode {
            IndentMode::Soft => {
                let line = soft_line_break();
                line.fmt(f);
            }
            IndentMode::Block => {
                let line = hard_line_break();
                line.fmt(f);
            }
            IndentMode::SoftLineOrSpace | IndentMode::SoftSpace => {
                let line = soft_line_break_or_space();
                line.fmt(f);
            }
        }

        let elements_length = f.elements().len();

        Arguments::from(&self.content).fmt(f);

        debug_assert_ne!(
            elements_length,
            f.elements().len(),
            "BlockIndent's content must produce at least one element"
        );

        f.write_element(FormatElement::Tag(EndIndent));

        match self.mode {
            IndentMode::Soft => {
                let line = soft_line_break();
                line.fmt(f);
            }
            IndentMode::Block => {
                let line = hard_line_break();
                line.fmt(f);
            }
            IndentMode::SoftSpace => {
                let line = soft_line_break_or_space();
                line.fmt(f);
            }
            IndentMode::SoftLineOrSpace => (),
        }
    }
}

impl<C> std::fmt::Debug for BlockIndent<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self.mode {
            IndentMode::Soft => "SoftBlockIndent",
            IndentMode::Block => "HardBlockIndent",
            IndentMode::SoftLineOrSpace => "SoftLineIndentOrSpace",
            IndentMode::SoftSpace => "SoftSpaceBlockIndent",
        };

        f.debug_tuple(name).field(&"{{content}}").finish()
    }
}

// ---------------------------------------------------------------------------
// Group
// ---------------------------------------------------------------------------

/// Creates a logical `Group` around the content.
#[inline]
pub fn group<'ast, C>(content: &impl Format<'ast, C>) -> Group<'_, 'ast, C> {
    Group {
        content: Argument::new(content),
        group_id: None,
        mode: GroupMode::Flat,
        fits_all_lines: false,
        fits_last_line: false,
        tries_layouts: false,
        nests_layouts: false,
        tries_line_first: false,
        keeps_order: false,
        first_operand: false,
    }
}

#[derive(Copy, Clone)]
pub struct Group<'fmt, 'ast, C> {
    content: Argument<'fmt, 'ast, C>,
    #[expect(clippy::struct_field_names)] // Keep the name the same as it is in the original source
    group_id: Option<GroupId>,
    mode: GroupMode,
    fits_all_lines: bool,
    fits_last_line: bool,
    tries_layouts: bool,
    nests_layouts: bool,
    tries_line_first: bool,
    keeps_order: bool,
    first_operand: bool,
}

impl<C> Group<'_, '_, C> {
    #[must_use]
    pub fn with_group_id(mut self, group_id: Option<GroupId>) -> Self {
        self.group_id = group_id;
        self
    }

    /// Changes the [PrintMode] of the group from `Flat` to `Expanded`.
    #[must_use]
    pub fn should_expand(mut self, should_expand: bool) -> Self {
        self.mode = if should_expand { GroupMode::Expand } else { GroupMode::Flat };
        self
    }

    /// Writes the group with `mode`, as the methods for each mode do.
    #[must_use]
    pub fn with_mode(mut self, mode: GroupMode) -> Self {
        self.mode = mode;
        self
    }

    /// Prints the group expanded without expanding the groups around it; see
    /// [tag::GroupMode::ExpandAlone].
    #[must_use]
    pub fn expand_alone(mut self) -> Self {
        self.mode = GroupMode::ExpandAlone;
        self
    }

    /// Try surrounding breaks before breaking this group.
    #[must_use]
    pub fn measure_flat(mut self) -> Self {
        self.mode = GroupMode::MeasureFlat;
        self
    }

    /// Try every other break, those of [`measure_flat`](Self::measure_flat) groups
    /// included, before breaking this group.
    #[must_use]
    pub fn last_resort(mut self) -> Self {
        self.mode = GroupMode::LastResort;
        self
    }

    /// Break the group only where each of its lines then fits with the groups
    /// inside it flat; see [tag::GroupMode::FlatLines].
    #[must_use]
    pub fn breaks_into_flat_lines(mut self) -> Self {
        self.mode = GroupMode::FlatLines;
        self
    }

    /// Measure every line of the flat content; see [tag::Group::with_fits_all_lines].
    #[must_use]
    pub fn fits_all_lines(mut self, fits_all_lines: bool) -> Self {
        self.fits_all_lines = fits_all_lines;
        self
    }

    /// Measure the last line of the expanded content; see [tag::Group::with_fits_last_line].
    #[must_use]
    pub fn fits_last_line(mut self, fits_last_line: bool) -> Self {
        self.fits_last_line = fits_last_line;
        self
    }

    /// Break the line before the content after the group by layouts; see
    /// [tag::Group::with_tries_layouts].
    #[must_use]
    pub fn tries_layouts(mut self) -> Self {
        self.tries_layouts = true;
        self
    }

    /// Try the layouts of the first group in the content that tries layouts
    /// too, each with this group flat and then broken; see
    /// [tag::Group::with_nests_layouts].
    #[must_use]
    pub fn nests_layouts(mut self, nests_layouts: bool) -> Self {
        self.nests_layouts = nests_layouts;
        self
    }

    /// Try the nested group's second and third layouts with this group flat
    /// first; see [tag::Group::with_tries_line_first].
    #[must_use]
    pub fn tries_line_first(mut self, tries_line_first: bool) -> Self {
        self.tries_line_first = tries_line_first;
        self
    }

    /// Try the layouts in their order, whatever the content's width; see
    /// [tag::Group::with_keeps_order].
    #[must_use]
    pub fn keeps_order(mut self, keeps_order: bool) -> Self {
        self.keeps_order = keeps_order;
        self
    }

    /// Keep the group flat in the layouts that keep first operands on one line;
    /// see [tag::Group::with_first_operand].
    #[must_use]
    pub fn first_operand(mut self) -> Self {
        self.first_operand = true;
        self
    }
}

impl<'ast, C> Format<'ast, C> for Group<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartGroup(
            tag::Group::new()
                .with_id(self.group_id)
                .with_mode(self.mode)
                .with_fits_all_lines(self.fits_all_lines)
                .with_fits_last_line(self.fits_last_line)
                .with_tries_layouts(self.tries_layouts)
                .with_nests_layouts(self.nests_layouts)
                .with_tries_line_first(self.tries_line_first)
                .with_keeps_order(self.keeps_order)
                .with_first_operand(self.first_operand),
        )));

        Arguments::from(&self.content).fmt(f);

        f.write_element(FormatElement::Tag(EndGroup));
    }
}

impl<C> std::fmt::Debug for Group<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroupElements")
            .field("group_id", &self.group_id)
            .field("mode", &self.mode)
            .field("fits_all_lines", &self.fits_all_lines)
            .field("fits_last_line", &self.fits_last_line)
            .field("tries_layouts", &self.tries_layouts)
            .field("nests_layouts", &self.nests_layouts)
            .field("tries_line_first", &self.tries_line_first)
            .field("keeps_order", &self.keeps_order)
            .field("first_operand", &self.first_operand)
            .field("content", &"{{content}}")
            .finish()
    }
}

// ---------------------------------------------------------------------------
// ExpandParent
// ---------------------------------------------------------------------------

/// IR element that forces the parent group to print in expanded mode.
pub const fn expand_parent() -> ExpandParent {
    ExpandParent
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct ExpandParent;

impl<C> Format<'_, C> for ExpandParent {
    fn fmt(&self, f: &mut Formatter<'_, '_, C>) {
        f.write_element(FormatElement::ExpandParent);
    }
}

// ---------------------------------------------------------------------------
// IfGroupBreaks
// ---------------------------------------------------------------------------

/// Adds a conditional content that is emitted only if it isn't inside an enclosing `Group` that
/// is printed on a single line.
///
/// NOTE: A conditional tag is NOT an expansion boundary.
/// An expanding element inside the content (a hard line break above all) expands
/// the enclosing groups (the printer's group analysis, `format_element/flat.rs`) even when the branch is never printed.
/// For a line break inside the body use [`hard_line_break().without_expand_parent()`](Line::without_expand_parent),
/// keeping a plain [hard_line_break] only when every enclosing group must break whenever this construct is emitted at all.
#[inline]
pub fn if_group_breaks<'ast, C, Content>(content: &Content) -> IfGroupBreaks<'_, 'ast, C>
where
    Content: Format<'ast, C>,
{
    IfGroupBreaks { content: Argument::new(content), group_id: None, mode: PrintMode::Expanded }
}

/// Adds a conditional content specific for `Group`s that fit on a single line.
#[inline]
pub fn if_group_fits_on_line<'ast, C, Content>(flat_content: &Content) -> IfGroupBreaks<'_, 'ast, C>
where
    Content: Format<'ast, C>,
{
    IfGroupBreaks { mode: PrintMode::Flat, group_id: None, content: Argument::new(flat_content) }
}

#[derive(Copy, Clone)]
pub struct IfGroupBreaks<'a, 'ast, C> {
    content: Argument<'a, 'ast, C>,
    group_id: Option<GroupId>,
    mode: PrintMode,
}

impl<C> IfGroupBreaks<'_, '_, C> {
    /// Inserts some content that the printer only prints if the group with the specified `group_id`
    /// is printed in multiline mode.
    #[must_use]
    pub fn with_group_id(mut self, group_id: Option<GroupId>) -> Self {
        self.group_id = group_id;
        self
    }
}

impl<'ast, C> Format<'ast, C> for IfGroupBreaks<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartConditionalContent(
            Condition::new(self.mode).with_group_id(self.group_id),
        )));
        self.content.fmt(f);
        f.write_element(FormatElement::Tag(EndConditionalContent));
    }
}

impl<C> std::fmt::Debug for IfGroupBreaks<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self.mode {
            PrintMode::Flat => "IfGroupFitsOnLine",
            PrintMode::Expanded => "IfGroupBreaks",
        };

        f.debug_struct(name)
            .field("group_id", &self.group_id)
            .field("content", &"{{content}}")
            .finish()
    }
}

// ---------------------------------------------------------------------------
// IndentIfGroupBreaks
// ---------------------------------------------------------------------------

/// Increases the indent level by one if the group with the specified id breaks.
#[inline]
pub fn indent_if_group_breaks<'a, 'ast, C, Content>(
    content: &'a Content,
    group_id: GroupId,
) -> IndentIfGroupBreaks<'a, 'ast, C>
where
    Content: Format<'ast, C>,
{
    IndentIfGroupBreaks { group_id, content: Argument::new(content), align: None }
}

/// Aligns by `count` columns if the group with the specified id breaks.
///
/// The alignment counterpart of [`indent_if_group_breaks`], for a continuation
/// whose width is set independently of the structural indent step.
///
/// # Panics
///
/// Panics if `count` is `0`.
#[inline]
pub fn align_if_group_breaks<'a, 'ast, C, Content>(
    count: u8,
    content: &'a Content,
    group_id: GroupId,
) -> IndentIfGroupBreaks<'a, 'ast, C>
where
    Content: Format<'ast, C>,
{
    IndentIfGroupBreaks {
        group_id,
        content: Argument::new(content),
        align: Some(NonZeroU8::new(count).expect("Alignment count must be a non-zero number.")),
    }
}

#[derive(Copy, Clone)]
pub struct IndentIfGroupBreaks<'a, 'ast, C> {
    content: Argument<'a, 'ast, C>,
    group_id: GroupId,
    align: Option<NonZeroU8>,
}

impl<'ast, C> Format<'ast, C> for IndentIfGroupBreaks<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        f.write_element(FormatElement::Tag(StartIndentIfGroupBreaks(self.group_id, self.align)));
        Arguments::from(&self.content).fmt(f);
        f.write_element(FormatElement::Tag(EndIndentIfGroupBreaks(self.group_id)));
    }
}

impl<C> std::fmt::Debug for IndentIfGroupBreaks<'_, '_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IndentIfGroupBreaks")
            .field("group_id", &self.group_id)
            .field("content", &"{{content}}")
            .finish()
    }
}

// ---------------------------------------------------------------------------
// BestFitting
// ---------------------------------------------------------------------------

/// Stages one [`FormatElement::BestFitting`] variant and moves it into the arena.
///
/// This is the single place encoding the variant shape the printer's [`crate::BestFittingElement`] relies on:
/// an entry-tag-wrapped arena slice.
pub fn best_fitting_variant<'ast, C>(
    f: &mut Formatter<'_, 'ast, C>,
    content: impl FnOnce(&mut Formatter<'_, 'ast, C>),
) -> &'ast [FormatElement<'ast>] {
    f.format_to_vec(|f| {
        f.write_element(FormatElement::Tag(StartEntry));
        content(f);
        f.write_element(FormatElement::Tag(EndEntry));
    })
    .into_arena_slice()
}

/// The first variant is the most flat, and the last is the most expanded variant.
/// See [`crate::best_fitting!`] macro for a more in-detail documentation
#[derive(Copy, Clone)]
pub struct BestFitting<'fmt, 'ast, C> {
    variants: Arguments<'fmt, 'ast, C>,
}

impl<'fmt, 'ast, C> BestFitting<'fmt, 'ast, C> {
    /// Creates a new best fitting IR with the given variants. The printer
    /// panics if the slice lacks the least or the most expanded variant, so
    /// use the `best_fitting![least_expanded, most_expanded]` macro instead.
    #[doc(hidden)]
    pub fn from_arguments_unchecked(variants: Arguments<'fmt, 'ast, C>) -> Self {
        assert!(
            variants.0.len() >= 2,
            "Requires at least the least expanded and most expanded variants"
        );

        Self { variants }
    }
}

impl<'ast, C> Format<'ast, C> for BestFitting<'_, 'ast, C> {
    fn fmt(&self, f: &mut Formatter<'_, 'ast, C>) {
        let variants = self.variants.items();

        let mut formatted_variants = Vec::with_capacity(variants.len());

        for variant in variants {
            formatted_variants.push(best_fitting_variant(f, |buffer| {
                buffer.write_fmt(Arguments::from(variant));
            }));
        }

        let formatted_variants = ArenaVec::from_iter_in(formatted_variants, f);

        // SAFETY: The constructor guarantees that there are always at least two variants. It's, therefore,
        // safe to call into the unsafe `from_vec_unchecked` function
        let element = unsafe {
            FormatElement::BestFitting(crate::BestFittingElement::from_vec_unchecked(
                formatted_variants,
            ))
        };

        f.write_element(element);
    }
}

// ---------------------------------------------------------------------------
// JoinBuilder
// ---------------------------------------------------------------------------

/// Builder to join together a sequence of content.
/// See [Formatter::join]
#[must_use = "must eventually call `finish()` on Format builders"]
pub struct JoinBuilder<'fmt, 'buf, 'ast, Separator, C> {
    pub(crate) fmt: &'fmt mut Formatter<'buf, 'ast, C>,
    with: Option<Separator>,
    has_elements: bool,
}

impl<'fmt, 'buf, 'ast, Separator, C> JoinBuilder<'fmt, 'buf, 'ast, Separator, C>
where
    Separator: Format<'ast, C>,
{
    /// Creates a new instance that joins the elements without a separator
    pub fn new(fmt: &'fmt mut Formatter<'buf, 'ast, C>) -> Self {
        Self { fmt, has_elements: false, with: None }
    }

    /// Creates a new instance that prints the passed separator between every two entries.
    pub fn with_separator(fmt: &'fmt mut Formatter<'buf, 'ast, C>, with: Separator) -> Self {
        Self { fmt, has_elements: false, with: Some(with) }
    }

    /// Adds a new entry to the join output.
    pub fn entry(&mut self, entry: &dyn Format<'ast, C>) -> &mut Self {
        if let Some(with) = &self.with
            && self.has_elements
        {
            with.fmt(self.fmt);
        }
        self.has_elements = true;

        entry.fmt(self.fmt);

        self
    }

    /// Adds the contents of an iterator of entries to the join output.
    pub fn entries<F, I>(&mut self, entries: I) -> &mut Self
    where
        F: Format<'ast, C>,
        I: IntoIterator<Item = F>,
    {
        for entry in entries {
            self.entry(&entry);
        }

        self
    }

    #[expect(clippy::unused_self)]
    pub fn finish(self) {}
}

// ---------------------------------------------------------------------------
// FillBuilder
// ---------------------------------------------------------------------------

/// Builder to fill as many elements as possible on a single line.
#[must_use = "must eventually call `finish()` on Format builders"]
pub struct FillBuilder<'fmt, 'buf, 'ast, C> {
    fmt: &'fmt mut Formatter<'buf, 'ast, C>,
    empty: bool,
}

impl<'fmt, 'buf, 'ast, C> FillBuilder<'fmt, 'buf, 'ast, C> {
    pub fn new(fmt: &'fmt mut Formatter<'buf, 'ast, C>) -> Self {
        fmt.write_element(FormatElement::Tag(StartFill));

        Self { fmt, empty: true }
    }

    /// Adds an iterator of entries to the fill output. Uses the passed `separator` to separate any two items.
    pub fn entries<F, I>(&mut self, separator: &dyn Format<'ast, C>, entries: I) -> &mut Self
    where
        F: Format<'ast, C>,
        I: IntoIterator<Item = F>,
    {
        for entry in entries {
            self.entry(separator, &entry);
        }

        self
    }

    /// Adds a new entry to the fill output. The `separator` isn't written if this is the first element in the list.
    pub fn entry(
        &mut self,
        separator: &dyn Format<'ast, C>,
        entry: &dyn Format<'ast, C>,
    ) -> &mut Self {
        if self.empty {
            self.empty = false;
        } else {
            self.fmt.write_element(FormatElement::Tag(StartEntry));
            separator.fmt(self.fmt);
            self.fmt.write_element(FormatElement::Tag(EndEntry));
        }

        self.fmt.write_element(FormatElement::Tag(StartEntry));
        entry.fmt(self.fmt);
        self.fmt.write_element(FormatElement::Tag(EndEntry));

        self
    }

    /// Finishes the output and returns any error encountered
    pub fn finish(&mut self) {
        self.fmt.write_element(FormatElement::Tag(EndFill));
    }
}
