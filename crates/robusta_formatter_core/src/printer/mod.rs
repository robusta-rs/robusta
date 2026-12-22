// Directory adapted from https://github.com/oxc-project/oxc/tree/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_formatter_core/src/printer

mod call_stack;
pub mod error;
mod line_suffixes;
mod options;
mod queue;
mod stack;

use std::num::NonZeroU8;

pub use options::*;
use robusta_data_structures::code_buffer::{self, CodeBuffer};
use unicode_width::UnicodeWidthChar;

use crate::{
    ActualStart, BestFittingElement, Condition, DedentMode, FormatElement, GroupId, GroupMode,
    IndentStyle, IndentWidth, InvalidDocumentError, LineMode, PrintError, PrintMode, Tag, TagKind,
    format_element::{
        TextWidth,
        flat::{Analyzer, Flat, FlatTag, ends_group_at},
        tag,
    },
    text_width,
};

use self::call_stack::{
    CallStack, FitsCallStack, FitsIndentStack, IndentStack, PrintCallStack, PrintElementArgs,
    PrintIndentStack, StackFrame, SuffixStack,
};
use self::line_suffixes::{LineSuffixEntry, LineSuffixes};
use self::queue::{
    AllPredicate, FitsEndPredicate, FitsQueue, PrintQueue, Queue, SingleEntryPredicate,
    end_of_content,
};

pub type PrintResult<T> = Result<T, PrintError>;

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Printed {
    code: String,
}

impl Printed {
    pub fn new(code: String) -> Self {
        Self { code }
    }

    /// Access the resulting code, borrowing the result
    pub fn as_code(&self) -> &str {
        &self.code
    }

    /// Access the resulting code, consuming the result
    pub fn into_code(self) -> String {
        self.code
    }
}

/// Prints the format elements into a string
#[derive(Debug, Default)]
pub struct Printer<'a> {
    options: PrinterOptions,
    state: PrinterState<'a>,
}

impl<'a> Printer<'a> {
    pub fn new(options: PrinterOptions) -> Self {
        Self::with_capacity(0, options)
    }

    /// Construct a [`Printer`] with the underlying output buffer pre-sized to
    /// at least `capacity` bytes.
    ///
    /// Use the source-text length as the hint when known — formatted output is
    /// typically within a small factor of the input size, so this eliminates
    /// the doubling-growth reallocations of a multi-megabyte buffer (each of
    /// which copies the full buffer's bytes).
    pub fn with_capacity(capacity: usize, options: PrinterOptions) -> Self {
        let (indent_char, indent_width) = match options.indent_style() {
            IndentStyle::Tab => (code_buffer::IndentChar::Tab, 1),
            IndentStyle::Space => {
                (code_buffer::IndentChar::Space, options.indent_width().value() as usize)
            }
        };
        let buffer = CodeBuffer::with_capacity_and_indent(capacity, indent_char, indent_width);
        Self { options, state: PrinterState::new(buffer) }
    }

    /// Prints the passed in element as well as all its content
    ///
    /// # Errors
    ///
    /// Returns a [`PrintError`] if the document contains invalid or unbalanced elements.
    pub fn print(self, document: &'a [FormatElement<'a>]) -> PrintResult<Printed> {
        self.print_with_indent(document, 0)
    }

    /// Prints the passed in element as well as all its content,
    /// starting at the specified indentation level
    ///
    /// # Errors
    ///
    /// Returns a [`PrintError`] if the document contains invalid or unbalanced elements.
    pub fn print_with_indent(
        mut self,
        document: &'a [FormatElement<'a>],
        indent: u16,
    ) -> PrintResult<Printed> {
        let mut stack = PrintCallStack::new(PrintElementArgs::new());
        let mut queue: PrintQueue<'a> = PrintQueue::new(document);
        let mut indent_stack =
            PrintIndentStack::new(Indention { level: indent, ..Indention::default() });

        while let Some(element) = queue.pop() {
            self.print_element(&mut stack, &mut indent_stack, &mut queue, element)?;

            if queue.is_empty() {
                self.flush_line_suffixes(&mut queue, &mut stack, &mut indent_stack, None);
            }
        }

        Ok(Printed::new(self.state.buffer.into_string()))
    }

    /// Prints a single element and push the following elements to queue
    fn print_element(
        &mut self,
        stack: &mut PrintCallStack,
        indent_stack: &mut PrintIndentStack,
        queue: &mut PrintQueue<'a>,
        element: &'a FormatElement,
    ) -> PrintResult<()> {
        use Tag::{
            EndAlign, EndAlignToColumn, EndConditionalContent, EndDedent, EndEntry, EndFill,
            EndGroup, EndIndent, EndIndentFromLine, EndIndentIfGroupBreaks, EndLineSuffix,
            EndMarkAsRoot, EndPrefix, StartAlign, StartAlignToColumn, StartConditionalContent,
            StartDedent, StartEntry, StartFill, StartGroup, StartIndent, StartIndentFromLine,
            StartIndentIfGroupBreaks, StartLineSuffix, StartMarkAsRoot, StartPrefix,
        };

        let args = stack.top();
        match element {
            FormatElement::Space => {
                if self.state.line_width > 0 {
                    self.state.pending_space = true;
                }
            }

            FormatElement::Token { .. } | FormatElement::Text { .. } => {
                self.print_leaf(element, args.mode());
            }
            FormatElement::Line(line_mode) => {
                if self.print_leaf(element, args.mode()) {
                    return Ok(());
                }
                // Not a flat soft line: it breaks a flat group
                if args.mode().is_flat() {
                    self.state.measured_group_fits = false;
                }

                if self.state.line_suffixes.has_pending() {
                    self.flush_line_suffixes(queue, stack, indent_stack, Some(element));
                    return Ok(());
                }

                if let LineMode::ExactLineBreaks(count) = line_mode {
                    // Exactly `count` breaks, exempt from the collapsing and capping below (see `exact_line_breaks`).
                    // From mid-line the first break ends the current line;
                    // the rest (all of them from the start of a line) are blank lines, which carry no indention of their own.
                    let count = count.get();
                    // A blank line is left behind from the start of a line always,
                    // mid-line only when a break remains after the line-ending one.
                    let leaves_blank = count > 1 || self.state.line_width == 0;
                    let indention = indent_stack.indention();
                    for _ in 0..count {
                        self.print_line_break(indention);
                    }
                    self.state.has_empty_line = leaves_blank;
                    self.state.pending_space = false;
                    return Ok(());
                }

                if line_mode == &LineMode::Literal {
                    // Prettier's literal line (`doc.literal` in `printDocToString`):
                    // pending indention/space materialize as-is, the newline always prints
                    // (even on an empty line), and the next line starts at the marked root
                    // indention, which stays pending until content claims it.
                    self.flush_pending_indention_and_space();
                    self.print_char('\n');
                    self.state.line_indent = LineIndention::new(indent_stack.root());
                    self.state.has_empty_line = false;
                    return Ok(());
                }

                // Only print a newline if the current line isn't already empty.
                //
                // No end-of-line trimming happens here: pending space and indent never
                // materialize at a line end, and keeping text trimmed is its emitter's job.
                let indention = indent_stack.indention();
                if self.state.line_width > 0 {
                    self.print_line_break(indention);
                    self.state.has_empty_line = false;
                }

                // Print a second line break if this is an empty line
                if line_mode == &LineMode::Empty && !self.state.has_empty_line {
                    self.print_line_break(indention);
                    self.state.has_empty_line = true;
                }

                self.state.pending_space = false;
                self.state.line_indent = LineIndention::new(indention);
            }

            FormatElement::ExpandParent => {
                // Handled by the group analysis (`format_element/flat.rs`)
            }

            FormatElement::LineIndent => {
                self.flush_pending_indention_and_space();
                self.print_indention(indent_stack.indention());
            }

            FormatElement::LineSuffixBoundary => {
                const HARD_BREAK: &FormatElement = &FormatElement::Line(LineMode::Hard);
                self.flush_line_suffixes(queue, stack, indent_stack, Some(HARD_BREAK));
            }

            FormatElement::BestFitting(best_fitting) => {
                self.print_best_fitting(best_fitting, queue, stack, indent_stack)?;
            }

            FormatElement::Interned(content) => {
                queue.extend_back(content);
            }

            FormatElement::Tag(StartGroup(group)) => {
                if !group.is_computed() {
                    self.state.analyzer.analyze_group(group, queue.current(), queue.rest());
                }
                let group_mode = if group.mode().is_flat() {
                    match args.mode() {
                        PrintMode::Flat
                            if self.state.measured_group_fits && !group.nests_layouts() =>
                        {
                            // A parent group has already verified that this group fits on a single line
                            // Thus, just continue in flat mode. A group that nests layouts tries
                            // them still, as the parent measured it only flat.
                            PrintMode::Flat
                        }
                        _ if group.tries_layouts() => {
                            self.layouts_mode(group, queue, stack, indent_stack)?
                        }
                        // The printer is either in expanded mode or it's necessary to re-measure if the group fits
                        // because the printer printed a line break
                        _ => {
                            self.state.measured_group_fits = true;

                            if let Some(id) = group.id() {
                                self.state.group_modes.insert_print_mode(id, PrintMode::Flat);
                            }

                            // Measure to see if the group fits up on a single line. If that's the case,
                            // print the group in "flat" mode, otherwise continue in expanded mode
                            let fits = self.fits_with(queue, stack, indent_stack, group)?;

                            if fits {
                                PrintMode::Flat
                            } else if group.mode() == GroupMode::FlatLines
                                && !self.fits_flat_lines(group, queue, stack, indent_stack)?
                            {
                                // The content prints as it would without the group, which
                                // counts as flat for the content conditional on it.
                                self.state.measured_group_fits = false;
                                if let Some(id) = group.id() {
                                    self.state.group_modes.insert_print_mode(id, PrintMode::Flat);
                                }
                                stack.push(TagKind::Group, args);
                                return Ok(());
                            } else {
                                PrintMode::Expanded
                            }
                        }
                    }
                } else {
                    PrintMode::Expanded
                };

                if let Some(id) = group.id() {
                    self.state.group_modes.insert_print_mode(id, group_mode);
                }

                // Nothing in a group with a summary is left to decide once it prints flat,
                // but a group in it that nests layouts
                if group_mode.is_flat()
                    && let Some((flat, len)) = flat_in_place(group, queue.current())
                    && !flat.nested_layouts()
                {
                    #[cfg(debug_assertions)]
                    let depth = stack.stack().len();
                    self.print_flat(&queue.current()[..len], stack);
                    #[cfg(debug_assertions)]
                    assert_eq!(
                        stack.stack().len(),
                        depth,
                        "a start tag without its end tag in a group with a flat summary"
                    );
                    queue.skip(len + 1);
                } else {
                    stack.push(TagKind::Group, args.with_print_mode(group_mode));
                }
            }

            FormatElement::Tag(StartFill) => {
                self.print_fill_entries(queue, stack, indent_stack)?;
            }

            FormatElement::Tag(StartIndent) => {
                indent_stack.indent(self.options.indent_style());
                stack.push(TagKind::Indent, args);
            }

            FormatElement::Tag(StartDedent(mode)) => {
                match mode {
                    DedentMode::Level => indent_stack.start_dedent(),
                    DedentMode::Root => indent_stack.reset_indent(),
                }
                stack.push(TagKind::Dedent, args);
            }

            FormatElement::Tag(StartAlign(align)) => {
                indent_stack.align(align.count());
                stack.push(TagKind::Align, args);
            }

            FormatElement::Tag(StartAlignToColumn) => {
                indent_stack.push(self.state.line_indent.align_to_column(
                    self.state.line_width,
                    self.state.pending_space,
                    self,
                ));
                stack.push(TagKind::AlignToColumn, args);
            }

            FormatElement::Tag(StartIndentFromLine(levels)) => {
                indent_stack.push(self.state.line_indent.indent_from_line(
                    self.state.line_width,
                    self.state.pending_space,
                    *levels,
                    self,
                ));
                stack.push(TagKind::IndentFromLine, args);
            }

            FormatElement::Tag(StartPrefix(prefix)) => {
                indent_stack.prefix(
                    *prefix,
                    &mut self.state.prefix_nodes,
                    self.options.indent_style(),
                );
                stack.push(TagKind::Prefix, args);
            }

            FormatElement::Tag(StartMarkAsRoot) => {
                indent_stack.mark_root();
                stack.push(TagKind::MarkAsRoot, args);
            }

            FormatElement::Tag(tag @ EndMarkAsRoot) => {
                stack.pop(tag.kind())?;
                indent_stack.end_mark_root();
            }

            FormatElement::Tag(StartConditionalContent(Condition { mode, group_id })) => {
                let group_mode = match group_id {
                    None => args.mode(),
                    Some(id) => self.state.group_modes.unwrap_print_mode(*id, element),
                };

                if group_mode == *mode {
                    stack.push(TagKind::ConditionalContent, args);
                } else {
                    queue.skip_content(TagKind::ConditionalContent);
                }
            }

            FormatElement::Tag(StartIndentIfGroupBreaks(group_id, align)) => {
                let indented = self.state.group_modes.unwrap_print_mode(*group_id, element)
                    == PrintMode::Expanded;

                if indented {
                    match align {
                        Some(count) => indent_stack.align(*count),
                        None => indent_stack.indent(self.options.indent_style()),
                    }
                }

                stack.push(TagKind::IndentIfGroupBreaks, args.with_indented(indented));
            }

            FormatElement::Tag(StartLineSuffix) => {
                indent_stack.push_suffix(indent_stack.indention());
                self.state.line_suffixes.extend(args, queue.iter_content(TagKind::LineSuffix));
            }
            FormatElement::Tag(
                tag @ (Tag::StartLabelled(_) | Tag::StartOrdersLayouts(..) | StartEntry),
            ) => {
                stack.push(tag.kind(), args);
            }
            FormatElement::Tag(
                tag @ (Tag::EndLabelled
                | Tag::EndOrdersLayouts(_)
                | EndEntry
                | EndGroup
                | EndConditionalContent
                | EndFill),
            ) => {
                stack.pop(tag.kind())?;
            }
            FormatElement::Tag(tag @ EndIndentIfGroupBreaks(_)) => {
                // Undoes what the start tag did: the group's mode now may differ
                if stack.pop(tag.kind())?.indented() {
                    indent_stack.pop();
                }
            }
            FormatElement::Tag(
                tag @ (EndIndent | EndAlign | EndAlignToColumn | EndIndentFromLine | EndPrefix
                | EndLineSuffix),
            ) => {
                stack.pop(tag.kind())?;
                indent_stack.pop();
            }
            FormatElement::Tag(tag @ EndDedent(mode)) => {
                match mode {
                    DedentMode::Level => indent_stack.end_dedent(),
                    DedentMode::Root => indent_stack.pop(),
                }
                stack.pop(tag.kind())?;
            }
        }

        Ok(())
    }

    fn fits(
        &mut self,
        queue: &PrintQueue<'a>,
        stack: &PrintCallStack,
        indent_stack: &PrintIndentStack,
    ) -> PrintResult<bool> {
        let mut measure = FitsMeasurer::new(queue, stack, indent_stack, self);
        let result = measure.fits(&mut AllPredicate);
        measure.finish();
        result
    }

    /// Whether `group`, whose content the queue starts with, fits flat:
    /// its content is skipped by its flat summary where it has one.
    fn fits_with(
        &mut self,
        queue: &PrintQueue<'a>,
        stack: &PrintCallStack,
        indent_stack: &PrintIndentStack,
        group: &tag::Group,
    ) -> PrintResult<bool> {
        let flat_group = flat_in_place(group, queue.current());
        let mut measure = FitsMeasurer::new(queue, stack, indent_stack, self);
        measure.allow_fallback_breaks = group.mode().breaks_after_fallbacks();
        let skipped = flat_group.and_then(|(flat, len)| measure.skip_flat_group(flat, len));
        let result = match skipped {
            Some(Fits::No) => Ok(false),
            Some(_) => measure.fits(&mut AllPredicate),
            None => {
                // Not skipped: measured element by element, in the group
                let args = measure.stack.top().with_print_mode(PrintMode::Flat);
                measure
                    .stack
                    .push(TagKind::Group, args.with_fits_all_lines(group.fits_all_lines()));
                measure.fits(&mut AllPredicate)
            }
        };
        measure.finish();
        result
    }

    /// The mode of a group that [tries layouts](crate::format_element::tag::Group::with_tries_layouts):
    /// that of the first layout that fits.
    fn layouts_mode(
        &mut self,
        group: &tag::Group,
        queue: &PrintQueue<'a>,
        stack: &mut PrintCallStack,
        indent_stack: &PrintIndentStack,
    ) -> PrintResult<PrintMode> {
        let id = group.id().expect("a group that tries layouts has an id");
        let measure = |mode, content, nested| LayoutMeasure { group: id, mode, content, nested };
        self.state.measured_group_fits = true;
        if group.nests_layouts() {
            // The layouts that put the nested group's content on this line or whole on the next
            let line_layouts = if group.tries_line_first() { &LAYOUTS[1..4] } else { &[] };
            let line_layouts = line_layouts.iter().map(|&layout| (Some(layout), PrintMode::Flat));
            // The nested group's last layout, broken, ends the measurement at its line break.
            let nested_layouts = LAYOUTS.into_iter().map(Some).chain([None]).flat_map(|layout| {
                [PrintMode::Flat, PrintMode::Expanded].map(|mode| (layout, mode))
            });
            for (layout, mode) in line_layouts.chain(nested_layouts) {
                let nested = NestedMeasure { layout, group: None };
                let layout = measure(mode, ContentLayout::FirstLine, Some(nested));
                if self.layout_fits(layout, queue, stack, indent_stack)? {
                    return Ok(mode);
                }
            }
            let broken = measure(PrintMode::Flat, ContentLayout::FirstLineBroken, None);
            let fits = self.layout_fits(broken, queue, stack, indent_stack)?;
            return Ok(if fits { PrintMode::Flat } else { PrintMode::Expanded });
        }
        for (mode, content) in LAYOUTS {
            let content = match content {
                ContentLayout::NarrowLine if group.keeps_order() => ContentLayout::OneLine,
                content => content,
            };
            if self.layout_fits(measure(mode, content, None), queue, stack, indent_stack)? {
                return Ok(mode);
            }
        }
        Ok(PrintMode::Expanded)
    }

    /// Whether each line of a group that [breaks into flat lines](GroupMode::FlatLines)
    /// fits with the group broken and the groups inside it flat.
    fn fits_flat_lines(
        &mut self,
        group: &tag::Group,
        queue: &PrintQueue<'a>,
        stack: &mut PrintCallStack,
        indent_stack: &PrintIndentStack,
    ) -> PrintResult<bool> {
        let args = stack.top();
        if let Some(id) = group.id() {
            self.state.group_modes.insert_print_mode(id, PrintMode::Expanded);
        }
        stack.push(TagKind::Group, args.with_print_mode(PrintMode::Expanded));
        let mut measure = FitsMeasurer::new(queue, stack, indent_stack, self);
        measure.group_break_ahead = true;
        measure.flat_groups_ahead = true;
        let fits = measure.fits(&mut AllPredicate);
        measure.finish();
        stack.pop(TagKind::Group)?;
        fits
    }

    /// Whether the content after a group that tries layouts fits in `layout`.
    fn layout_fits(
        &mut self,
        layout: LayoutMeasure,
        queue: &PrintQueue<'a>,
        stack: &mut PrintCallStack,
        indent_stack: &PrintIndentStack,
    ) -> PrintResult<bool> {
        let args = stack.top();
        self.state.group_modes.insert_print_mode(layout.group, layout.mode);
        stack.push(TagKind::Group, args.with_print_mode(layout.mode));
        let mut measure = FitsMeasurer::new(queue, stack, indent_stack, self);
        measure.group_break_ahead = layout.mode.is_expanded();
        measure.line_before = Some(measure.line_past_indention());
        measure.layout = Some(layout);
        let fits = measure.fits(&mut AllPredicate);
        measure.finish();
        stack.pop(TagKind::Group)?;
        fits
    }

    /// Prints the content of a group that has a flat summary, flat:
    /// nothing in it depends on the state of the printer and it has no line break,
    /// so what is printed is its texts and spaces.
    ///
    /// `stack`: in debug builds, its tags are paired on the call stack as on the normal path,
    /// which returns an error for unbalanced tags where this would print them
    #[cfg_attr(
        not(debug_assertions),
        expect(
            clippy::only_used_in_recursion,
            reason = "the call stack is checked in debug builds only"
        )
    )]
    fn print_flat(&mut self, elements: &'a [FormatElement<'a>], stack: &mut PrintCallStack) {
        let mut i = 0;
        while let Some(element) = elements.get(i) {
            i += 1;
            #[cfg(debug_assertions)]
            if let FormatElement::Tag(tag) = element {
                // Content left out when flat is skipped below with its end tag
                let left_out = matches!(tag, Tag::StartConditionalContent(condition) if condition.mode == PrintMode::Expanded);
                if tag.is_start() {
                    if !left_out {
                        stack.push(tag.kind(), stack.top());
                    }
                } else if let Err(error) = stack.pop(tag.kind()) {
                    panic!("{error:?} in a group with a flat summary");
                }
            }
            match element {
                FormatElement::Token { .. }
                | FormatElement::Text { .. }
                | FormatElement::Line(LineMode::SoftOrSpace | LineMode::Soft) => {
                    self.print_leaf(element, PrintMode::Flat);
                }
                FormatElement::Space => {
                    if self.state.line_width > 0 {
                        self.state.pending_space = true;
                    }
                }
                FormatElement::Interned(content) => self.print_flat(content, stack),
                FormatElement::BestFitting(best_fitting) => {
                    self.print_flat(best_fitting.most_flat(), stack);
                }
                FormatElement::Tag(tag) => match tag.flat() {
                    FlatTag::StartConditional(PrintMode::Expanded) => {
                        // A conditional content in a group with a flat summary ends in its slice
                        i += end_of_content(&elements[i..], TagKind::ConditionalContent)
                            .expect("a conditional content does not end in its slice");
                    }
                    FlatTag::StartGroup(group) => {
                        if let Some(id) = group.id() {
                            self.state.group_modes.insert_print_mode(id, PrintMode::Flat);
                        }
                    }
                    // It indents only the lines inside it, and a flat group has none.
                    // Its group's mode is read as on the normal path, which panics on an unknown group
                    FlatTag::IndentIfGroupBreaks(id) => {
                        self.state.group_modes.unwrap_print_mode(id, element);
                    }
                    FlatTag::StartConditional(PrintMode::Flat)
                    | FlatTag::EndConditional
                    | FlatTag::EndGroup
                    | FlatTag::Neutral => {}
                    // A group that holds one has no summary (`Analyzer::walk`)
                    FlatTag::StartOpaque | FlatTag::EndLineSuffix | FlatTag::Unsupported => {
                        debug_assert!(false, "{element:?} in a group with a flat summary");
                    }
                },
                // A group that holds one of these has no summary (`Analyzer::walk`)
                FormatElement::Line(
                    LineMode::Hard
                    | LineMode::HardWithoutExpand
                    | LineMode::Empty
                    | LineMode::ExactLineBreaks(_)
                    | LineMode::Literal,
                )
                | FormatElement::ExpandParent
                | FormatElement::LineIndent
                | FormatElement::LineSuffixBoundary => {
                    debug_assert!(false, "{element:?} in a group with a flat summary");
                }
            }
        }
    }

    fn flush_line_suffixes(
        &mut self,
        queue: &mut PrintQueue<'a>,
        stack: &mut PrintCallStack,
        indent_stack: &mut PrintIndentStack,
        line_break: Option<&'a FormatElement>,
    ) {
        let suffixes = self.state.line_suffixes.take_pending();

        if suffixes.len() > 0 {
            // Print this line break element again once all the line suffixes have been flushed
            if let Some(line_break) = line_break {
                queue.push(line_break);
            }
            indent_stack.flush_suffixes();
            for entry in suffixes.rev() {
                match entry {
                    LineSuffixEntry::Suffix(suffix) => {
                        queue.push(suffix);
                    }
                    LineSuffixEntry::Args(args) => {
                        const LINE_SUFFIX_END: &FormatElement =
                            &FormatElement::Tag(Tag::EndLineSuffix);
                        stack.push(TagKind::LineSuffix, args);
                        queue.push(LINE_SUFFIX_END);
                    }
                }
            }
        }
    }

    fn print_best_fitting(
        &mut self,
        best_fitting: &'a BestFittingElement,
        queue: &mut PrintQueue<'a>,
        stack: &mut PrintCallStack,
        indent_stack: &mut PrintIndentStack,
    ) -> PrintResult<()> {
        let args = stack.top();

        if args.mode().is_flat() && self.state.measured_group_fits {
            queue.extend_back(best_fitting.most_flat());
            self.print_entry(queue, stack, indent_stack, args)
        } else {
            self.state.measured_group_fits = true;

            let (most_expanded, remaining_variants) =
                best_fitting.split_to_most_expanded_and_flat_variants();

            for variant in remaining_variants {
                // Test if this variant fits and if so, use it. Otherwise try the next
                // variant.

                // Try to fit only the first variant on a single line
                if !matches!(variant.first(), Some(&FormatElement::Tag(Tag::StartEntry))) {
                    return invalid_start_tag(TagKind::Entry, variant.first());
                }

                let entry_args = args.with_print_mode(PrintMode::Flat);

                // Skip the first element because we want to override the args for the entry and the
                // args must be popped from the stack as soon as it sees the matching end entry.
                let content = &variant[1..];

                queue.extend_back(content);
                stack.push(TagKind::Entry, entry_args);
                let variant_fits = self.fits(queue, stack, indent_stack)?;
                stack.pop(TagKind::Entry)?;

                // Remove the content slice because printing needs the variant WITH the start entry
                let popped_slice = queue.pop_slice();
                debug_assert_eq!(popped_slice, Some(content));

                if variant_fits {
                    queue.extend_back(variant);
                    return self.print_entry(queue, stack, indent_stack, entry_args);
                }
            }

            // No variant fits, take the last (most expanded) as fallback
            queue.extend_back(most_expanded);
            self.print_entry(queue, stack, indent_stack, args.with_print_mode(PrintMode::Expanded))
        }
    }

    /// Tries to fit as much content as possible on a single line.
    ///
    /// `Fill` is a sequence of *item*, *separator*, *item*, *separator*, *item*, ... entries.
    /// The goal is to fit as many items (with their separators) on a single line as possible and
    /// first expand the *separator* if the content exceeds the print width and only fallback to expanding
    /// the *item*s if the *item* or the *item* and the expanded *separator* don't fit on the line.
    ///
    /// The implementation handles the following 5 cases:
    ///
    /// * The *item*, *separator*, and the *next item* fit on the same line.
    ///   Print the *item* and *separator* in flat mode.
    /// * The *item* and *separator* fit on the line but there's not enough space for the *next item*.
    ///   Print the *item* in flat mode and the *separator* in expanded mode.
    /// * The *item* fits on the line but the *separator* does not in flat mode.
    ///   Print the *item* in flat mode and the *separator* in expanded mode.
    /// * The *item* fits on the line but the *separator* does not in flat **NOR** expanded mode.
    ///   Print the *item* and *separator* in expanded mode.
    /// * The *item* does not fit on the line.
    ///   Print the *item* and *separator* in expanded mode.
    fn print_fill_entries(
        &mut self,
        queue: &mut PrintQueue<'a>,
        stack: &mut PrintCallStack,
        indent_stack: &mut PrintIndentStack,
    ) -> PrintResult<()> {
        let args = stack.top();

        // It's already known that the content fit, print all items in flat mode.
        if self.state.measured_group_fits && args.mode().is_flat() {
            stack.push(TagKind::Fill, args.with_print_mode(PrintMode::Flat));
            return Ok(());
        }

        stack.push(TagKind::Fill, args);

        // This fill may itself be printed inside another fill's item;
        // its own decisions take over for the duration of this call
        // (a nested fill's entries pair with the nested fill's separators, not the outer one's).
        let saved_fill_separator_mode = self.state.fill_separator_mode.take();

        while matches!(queue.top(), Some(FormatElement::Tag(Tag::StartEntry))) {
            let mut measurer = FitsMeasurer::new_flat(queue, stack, indent_stack, self);

            // The number of item/separator pairs that fit on the same line.
            let mut flat_pairs = 0usize;
            let mut item_fits = measurer.fill_item_fits()?;

            let last_pair_layout = if item_fits {
                // Measure the remaining pairs until the first item or separator that does not fit (or the end of the fill element).
                // Optimisation to avoid re-measuring the next-item twice:
                // * Once when measuring if the *item*, *separator*, *next-item* fit
                // * A second time when measuring if *next-item*, *separator*, *next-next-item* fit.
                loop {
                    // Item that fits without a following separator.
                    if !matches!(measurer.queue.top(), Some(FormatElement::Tag(Tag::StartEntry))) {
                        // Attached closing syntax shares the last item's line.
                        break if measurer.queue.top() != Some(&FormatElement::Tag(Tag::EndFill))
                            || measurer.fill_tail_fits()?
                        {
                            FillPairLayout::Flat
                        } else {
                            FillPairLayout::Expanded
                        };
                    }

                    let separator_fits = measurer.fill_separator_fits(PrintMode::Flat)?;

                    // Item fits but the flat separator does not.
                    if !separator_fits {
                        break FillPairLayout::ItemMaybeFlat;
                    }

                    // Last item/separator pair that both fit
                    if !matches!(measurer.queue.top(), Some(FormatElement::Tag(Tag::StartEntry))) {
                        break FillPairLayout::Flat;
                    }

                    item_fits = measurer.fill_item_fits()?;

                    if item_fits && measurer.queue.top() == Some(&FormatElement::Tag(Tag::EndFill))
                    {
                        if measurer.fill_tail_fits()? {
                            flat_pairs += 1;
                            break FillPairLayout::Flat;
                        }
                        break FillPairLayout::ItemFlatSeparatorExpanded;
                    }

                    if item_fits {
                        flat_pairs += 1;
                    } else {
                        // Item and separator both fit, but the next element doesn't.
                        // Print the separator in expanded mode and then re-measure if the item now
                        // fits in the next iteration of the outer loop.
                        break FillPairLayout::ItemFlatSeparatorExpanded;
                    }
                }
            } else {
                // Neither item nor separator fit, print both in expanded mode.
                FillPairLayout::Expanded
            };

            measurer.finish();

            // Print all pairs that fit in flat mode.
            for _ in 0..flat_pairs {
                self.print_fill_item(
                    queue,
                    stack,
                    indent_stack,
                    args.with_print_mode(PrintMode::Flat),
                    PrintMode::Flat,
                )?;
                self.print_fill_separator(
                    queue,
                    stack,
                    indent_stack,
                    args.with_print_mode(PrintMode::Flat),
                )?;
            }

            let item_mode = match last_pair_layout {
                FillPairLayout::Flat | FillPairLayout::ItemFlatSeparatorExpanded => PrintMode::Flat,
                FillPairLayout::Expanded => PrintMode::Expanded,
                FillPairLayout::ItemMaybeFlat => {
                    let mut measurer = FitsMeasurer::new_flat(queue, stack, indent_stack, self);
                    // SAFETY: That the item fits is guaranteed by `ItemMaybeFlat`.
                    // Re-measuring is required to get the measurer in the correct state for measuring the separator.
                    assert!(measurer.fill_item_fits()?);
                    let separator_fits = measurer.fill_separator_fits(PrintMode::Expanded)?;
                    measurer.finish();

                    if separator_fits { PrintMode::Flat } else { PrintMode::Expanded }
                }
            };

            let separator_mode = match last_pair_layout {
                FillPairLayout::Flat => PrintMode::Flat,
                FillPairLayout::ItemFlatSeparatorExpanded
                | FillPairLayout::Expanded
                | FillPairLayout::ItemMaybeFlat => PrintMode::Expanded,
            };

            self.print_fill_item(
                queue,
                stack,
                indent_stack,
                args.with_print_mode(item_mode),
                separator_mode,
            )?;

            if matches!(queue.top(), Some(FormatElement::Tag(Tag::StartEntry))) {
                // Push a new stack frame with print mode `Flat` for the case where the separator gets printed in expanded mode
                // but does contain a group to ensure that the group will measure "fits" with the "flat" versions of the next item/separator.
                // (Sibling of the single-shot separator-mode hint in [Self::print_fill_item]:
                // this one covers walks escaping the separator, optimistically flat for all following entries;
                // the hint covers walks escaping the item, with the decided mode for exactly its separator.)
                stack.push(TagKind::Fill, args.with_print_mode(PrintMode::Flat));
                self.print_fill_separator(
                    queue,
                    stack,
                    indent_stack,
                    args.with_print_mode(separator_mode),
                )?;
                stack.pop(TagKind::Fill)?;
            }
        }

        self.state.fill_separator_mode = saved_fill_separator_mode;

        if queue.top() == Some(&FormatElement::Tag(Tag::EndFill)) {
            Ok(())
        } else {
            invalid_end_tag(TagKind::Fill, stack.top_kind())
        }
    }

    /// Semantic alias for [Self::print_entry] for fill items.
    ///
    /// `separator_mode` is the print mode the fill has already decided for the separator following this item;
    /// it is exposed through [PrinterState::fill_separator_mode] for the duration of the item,
    /// so that a fits measurement escaping the item's entry measures the separator as
    /// it will actually print instead of with the fill's own (expanded) mode.
    ///
    /// This mirrors Prettier, which pushes the decided separator command onto its command stack before printing the item,
    /// where a `shouldRemeasure` fits walk finds it.
    /// Without this, a flat-decided separator that holds expanded-only content before its line break
    /// would materialize that content during the walk and over-count the width,
    /// expanding a group that the fill already measured to fit.
    /// A frame-based version (like the `Fill(Flat)` wrapper around the expanded separator below) cannot express this:
    /// a frame's mode would also apply to every entry beyond the separator, while the decided mode holds for exactly one entry.
    fn print_fill_item(
        &mut self,
        queue: &mut PrintQueue<'a>,
        stack: &mut PrintCallStack,
        indent_stack: &mut PrintIndentStack,
        args: PrintElementArgs,
        separator_mode: PrintMode,
    ) -> PrintResult<()> {
        self.state.fill_separator_mode = Some(separator_mode);
        let result = self.print_entry(queue, stack, indent_stack, args);
        self.state.fill_separator_mode = None;
        result
    }

    /// Semantic alias for [Self::print_entry] for fill separators.
    fn print_fill_separator(
        &mut self,
        queue: &mut PrintQueue<'a>,
        stack: &mut PrintCallStack,
        indent_stack: &mut PrintIndentStack,
        args: PrintElementArgs,
    ) -> PrintResult<()> {
        self.print_entry(queue, stack, indent_stack, args)
    }

    /// Fully print an element (print the element itself and all its descendants)
    ///
    /// Unlike [`Self::print_element`], this function ensures the entire element has
    /// been printed when it returns and the queue is back to its original state
    fn print_entry(
        &mut self,
        queue: &mut PrintQueue<'a>,
        stack: &mut PrintCallStack,
        indent_stack: &mut PrintIndentStack,
        args: PrintElementArgs,
    ) -> PrintResult<()> {
        // A leaf alone (the words and separators of a filled paragraph):
        // printed without the entry frame and the walk
        if let Some(element) = queue.single_element_entry()
            && self.print_leaf(element, args.mode())
        {
            queue.skip_single_element_entry();
            return Ok(());
        }

        let start_entry = queue.top();

        if !matches!(start_entry, Some(&FormatElement::Tag(Tag::StartEntry))) {
            return invalid_start_tag(TagKind::Entry, start_entry);
        }

        let mut depth = 0;

        while let Some(element) = queue.pop() {
            match element {
                FormatElement::Tag(Tag::StartEntry) => {
                    // Handle the start of the first element by pushing the args on the stack.
                    if depth == 0 {
                        depth = 1;
                        stack.push(TagKind::Entry, args);
                        continue;
                    }

                    depth += 1;
                }
                FormatElement::Tag(Tag::EndEntry) => {
                    depth -= 1;
                    // Reached the end entry, pop the entry from the stack and return.
                    if depth == 0 {
                        stack.pop(TagKind::Entry)?;
                        return Ok(());
                    }
                }
                _ => {
                    // Fall through
                }
            }

            self.print_element(stack, indent_stack, queue, element)?;
        }

        invalid_end_tag(TagKind::Entry, stack.top_kind())
    }

    /// Prints `indention` (indent levels + align spaces) and adds its width to the current line.
    #[inline]
    fn print_indention(&mut self, indention: Indention) {
        if indention.is_empty() {
            return;
        }
        self.state.line_width +=
            indention.width(&self.state.prefix_nodes, self.options.indent_width());
        if indention.prefix.is_some() {
            self.emit_prefix_chain(indention, false);
        }
        self.emit_level_and_align(indention);
    }

    /// Writes `indention`'s prefix chain up to and including its last prefix
    /// (`trim_last`: up to its last visible one, without its trailing whitespace;
    /// the space prefixes after it are trailing whitespace too).
    /// Width is the caller's business.
    fn emit_prefix_chain(&mut self, indention: Indention, trim_last: bool) {
        let node =
            PrefixNode::get(&self.state.prefix_nodes, indention.prefix.expect("has a prefix"));
        if trim_last && node.prefix.is_spaces() {
            if node.before.prefix.is_some() {
                self.emit_prefix_chain(node.before, true);
            }
            return;
        }
        if node.before.prefix.is_some() {
            self.emit_prefix_chain(node.before, false);
        }
        self.emit_level_and_align(node.before);
        let prefix = node.prefix.text();
        self.state.buffer.print_str(if trim_last { prefix.trim_end() } else { prefix });
    }

    #[inline]
    fn emit_level_and_align(&mut self, indention: Indention) {
        self.state.buffer.print_indent(indention.level as usize);
        for _ in 0..indention.align {
            // SAFETY: `' '` is an valid ASCII character
            unsafe {
                self.state.buffer.print_byte_unchecked(b' ');
            }
        }
    }

    /// Ends the current line; `next` becomes the pending indention of the new one.
    ///
    /// Ending an empty line inside `prefix_align` still prints its prefixes, up to the last visible one trimmed:
    /// Prettier writes the whole indention at every newline and trims trailing whitespace at the next,
    /// so a blank line in a Javadoc comment is ` *`.
    /// The levels and aligns after the last prefix are that whitespace.
    #[inline]
    fn print_line_break(&mut self, next: Indention) {
        if self.state.line_width == 0 && self.state.line_indent.pending.prefix.is_some() {
            self.emit_prefix_chain(self.state.line_indent.pending, true);
        }
        self.print_char('\n');
        self.state.line_indent = LineIndention::new(next);
    }

    /// Prints an element that needs nothing but the print mode:
    /// a text, or a soft line in flat mode.
    /// Returns `false` for any other element, left to [`Self::print_element`].
    #[inline(always)]
    fn print_leaf(&mut self, element: &'a FormatElement, mode: PrintMode) -> bool {
        match element {
            FormatElement::Token { text } => self.print_text(Text::Token(text)),
            FormatElement::Text { text, width } => {
                // A flat group was measured up to the first newline only (`fits_text`),
                // what follows is measured again, as after a hard line
                if mode.is_flat() && width.is_multiline() {
                    self.state.measured_group_fits = false;
                }
                self.print_text(Text::Text { text, width: *width });
            }
            FormatElement::Line(LineMode::SoftOrSpace) if mode.is_flat() => {
                if self.state.line_width > 0 {
                    self.state.pending_space = true;
                }
            }
            FormatElement::Line(LineMode::Soft) if mode.is_flat() => {}
            _ => return false,
        }
        true
    }

    /// Materializes the pending indention and pending space before printing visible content.
    #[inline]
    fn flush_pending_indention_and_space(&mut self) {
        let pending_indent = std::mem::take(&mut self.state.line_indent.pending);
        self.print_indention(pending_indent);

        if self.state.pending_space {
            // SAFETY: `' '` is an valid ASCII character
            unsafe {
                self.state.buffer.print_byte_unchecked(b' ');
            }
            self.state.pending_space = false;
            self.state.line_width += 1;
        }
    }

    fn print_text(&mut self, text: Text) {
        self.flush_pending_indention_and_space();

        match text {
            Text::Token(text) => {
                self.state.buffer.print_str_short(text);
                self.state.line_width += text.len();
            }
            Text::Text { text, width } => {
                if width.is_multiline() {
                    let line_break_position = text.find('\n').unwrap_or(text.len());
                    let (first_line, remaining) = text.split_at(line_break_position);
                    self.state.buffer.print_str_short(first_line);
                    self.state.line_width += width.value() as usize;
                    // Print the remaining lines
                    for char in remaining.chars() {
                        self.print_char(char);
                    }
                } else {
                    self.state.buffer.print_str_short(text);
                    self.state.line_width += width.value() as usize;
                }
            }
        }

        self.state.has_empty_line = false;
    }

    fn print_char(&mut self, char: char) {
        if char == '\n' {
            // SAFETY: `line_ending` is one of `\n`, `\r\n` or `\r`, all valid ASCII sequences
            unsafe {
                self.state.buffer.print_bytes_unchecked(self.options.line_ending.as_bytes());
            }

            self.state.line_width = 0;
            self.state.line_indent = LineIndention::default();
        } else {
            let char_width = if char == '\t' {
                // SAFETY: `'\t'` is an valid ASCII character
                unsafe {
                    self.state.buffer.print_byte_unchecked(b'\t');
                }
                self.options.indent_width().value() as usize
            } else {
                self.state.buffer.print_char(char);
                char.width().unwrap_or(0)
            };

            self.state.line_width += char_width;
        }
    }
}

#[derive(Copy, Clone, Debug)]
enum FillPairLayout {
    /// The item, separator, and next item fit. Print the first item and the separator in flat mode.
    Flat,

    /// The item and separator fit but the next element does not. Print the item in flat mode and
    /// the separator in expanded mode.
    ItemFlatSeparatorExpanded,

    /// The item does not fit. Print the item and any potential separator in expanded mode.
    Expanded,

    /// The item fits but the separator does not in flat mode. If the separator fits in expanded mode then
    /// print the item in flat and the separator in expanded mode, otherwise print both in expanded mode.
    ItemMaybeFlat,
}

/// The flat summary of `group`, if `current` holds its content up to its end tag.
///
/// A summary's length counts the group's content in the slice it was written in.
/// The queue only ever holds that slice from right after the start tag on (or a shorter prefix of it),
/// or the one-element slices of a flushed line suffix, so finding the end tag `len` elements on is enough:
/// in a prefix the end tag is there or out of reach, and a one-element slice only passes for an empty group.
#[inline]
fn flat_in_place(group: &tag::Group, current: &[FormatElement]) -> Option<(Flat, usize)> {
    group.flat().filter(|&(_, len)| ends_group_at(current, 0, len))
}

/// Printer state that is global to all elements.
/// Stores the result of the print operation (buffer and mappings) and at what
/// position the printer currently is.
#[derive(Default, Debug)]
struct PrinterState<'a> {
    buffer: CodeBuffer,
    line_indent: LineIndention,
    pending_space: bool,
    measured_group_fits: bool,
    /// The already-decided print mode of the separator following the fill item that is currently being printed,
    /// set by [Printer::print_fill_item] so that a fits measurement escaping the item's entry measures the separator
    /// as it will actually print (Prettier keeps the decided separator command on its command stack, where its `fits` walk finds it).
    /// `None` outside of fill item printing.
    ///
    /// Known limitation: the hint is one fill level deep (`print_fill_entries` saves and clears the outer value around a nested fill).
    /// A walk that leaves the printed fill entirely and continues into an outer fill's entries measures
    /// that fill's separator with the fill frame's own mode again;
    /// covering any depth would need Prettier's full command-stack shape.
    fill_separator_mode: Option<PrintMode>,
    line_width: usize,
    has_empty_line: bool,
    line_suffixes: LineSuffixes<'a>,
    group_modes: GroupModes,
    analyzer: Analyzer<'a>,
    // Re-used queue to measure if a group fits. Optimisation to avoid re-allocating a new
    // vec everytime a group gets measured
    fits_stack: Vec<StackFrame>,
    fits_indent_stack: Vec<Indention>,
    fits_stack_tem_indent: Vec<Indention>,
    fits_root_indent_stack: Vec<Indention>,
    fits_queue: Vec<&'a [FormatElement<'a>]>,
    /// Every `prefix_align` entered so far (see [Indention]).
    prefix_nodes: Vec<PrefixNode>,
}

impl PrinterState<'_> {
    pub fn new(buffer: CodeBuffer) -> Self {
        Self {
            buffer,
            // Initialize `measured_group_fits` to true to indicate that groups are initially assumed to fit.
            measured_group_fits: true,
            ..Default::default()
        }
    }
}
/// Tracks the mode in which groups with ids are printed. Stores the groups at `group.id()` index.
/// This is based on the assumption that the group ids for a single document are dense.
#[derive(Debug, Default)]
struct GroupModes(Vec<Option<PrintMode>>);

impl GroupModes {
    fn insert_print_mode(&mut self, group_id: GroupId, mode: PrintMode) {
        let index = u32::from(group_id) as usize;

        if self.0.len() <= index {
            self.0.resize(index + 1, None);
        }

        self.0[index] = Some(mode);
    }

    fn get_print_mode(&self, group_id: GroupId) -> Option<PrintMode> {
        let index = u32::from(group_id) as usize;
        self.0.get(index).and_then(|option| option.as_ref().copied())
    }

    fn unwrap_print_mode(&self, group_id: GroupId, next_element: &FormatElement) -> PrintMode {
        self.get_print_mode(group_id).unwrap_or_else(|| {
            panic!("Expected group with id {group_id:?} to exist but it wasn't present in the document. Ensure that a group with such a document appears in the document before the element {next_element:?}.")
        })
    }
}

/// The indention of a line: `level` indent levels, then `align` spaces,
/// and before them (when `prefix` is set) the chain of `prefix_align` strings in effect,
/// each preceded by the indention it was added to.
///
/// `Copy`, so the stacks and the pending indent copy it freely;
/// a prefix chain is one index into [PrinterState::prefix_nodes], created by the `StartPrefix` tag only.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
struct Indention {
    /// Indent levels after the last prefix (all of them when there is none).
    level: u16,
    /// Align spaces after the last prefix.
    align: u8,
    /// How many `align` tags contributed to `align`
    /// (each becomes one tab in tab mode, see [Self::flush_align]).
    align_count: u8,
    /// The innermost `prefix_align` in effect.
    prefix: Option<PrefixId>,
}

// PERF: The stacks and the pending indent copy it on every indent tag and line break.
const _: () = assert!(size_of::<Indention>() == 8, "`Indention` size exceeds 8 bytes");

/// Index + 1 into [PrinterState::prefix_nodes].
type PrefixId = std::num::NonZeroU32;

/// One `prefix_align` in effect.
#[derive(Copy, Clone, Debug)]
struct PrefixNode {
    /// What prints before the prefix: the indention the prefix was added to (its own chain included).
    before: Indention,
    prefix: tag::Prefix,
}

impl PrefixNode {
    #[inline]
    fn get(nodes: &[PrefixNode], id: PrefixId) -> Self {
        nodes[id.get() as usize - 1]
    }
}

impl Indention {
    #[inline]
    const fn is_empty(self) -> bool {
        self.level == 0 && self.align == 0 && self.prefix.is_none()
    }

    /// In tab mode every `align` tag so far becomes one indent level
    /// (Prettier's `makeAlign`: aligns before an indent or a string align are flushed to tabs).
    fn flush_align(self, indent_style: IndentStyle) -> Self {
        if self.align > 0 && indent_style.is_tab() {
            Self {
                level: self.level + u16::from(self.align_count),
                align: 0,
                align_count: 0,
                ..self
            }
        } else {
            self
        }
    }

    /// Increments the level by one.
    fn increment_level(self, indent_style: IndentStyle) -> Self {
        let flushed = self.flush_align(indent_style);
        Self { level: flushed.level + 1, ..flushed }
    }

    /// Adds an `align` of `count` spaces to the current indention.
    fn set_align(self, count: NonZeroU8) -> Self {
        Self {
            align: self.align.saturating_add(count.get()),
            align_count: self.align_count.saturating_add(1),
            ..self
        }
    }

    /// Appends `prefix`: the current indention becomes what prints before it (`nodes` records that),
    /// and the new indention starts empty after it.
    fn set_prefix(
        self,
        prefix: tag::Prefix,
        nodes: &mut Vec<PrefixNode>,
        indent_style: IndentStyle,
    ) -> Self {
        nodes.push(PrefixNode { before: self.flush_align(indent_style), prefix });
        let id = PrefixId::new(u32::try_from(nodes.len()).expect("prefix count fits u32"))
            .expect("nodes.len() > 0 after push");
        Self { prefix: Some(id), ..Self::default() }
    }

    /// Columns this indention occupies.
    #[inline]
    fn width(self, nodes: &[PrefixNode], indent_width: IndentWidth) -> usize {
        let own = self.level as usize * indent_width.value() as usize + self.align as usize;
        match self.prefix {
            None => own,
            Some(id) => own + Self::chain_width(nodes, id, indent_width),
        }
    }

    // PERF: Out of line so that `width` stays small enough to be inlined.
    #[inline(never)]
    fn chain_width(nodes: &[PrefixNode], id: PrefixId, indent_width: IndentWidth) -> usize {
        let node = PrefixNode::get(nodes, id);
        node.before.width(nodes, indent_width)
            + text_width(node.prefix.text(), indent_width) as usize
    }
}

/// Keeps the line's indention after the pending whitespace has been consumed.
#[derive(Copy, Clone, Debug, Default)]
struct LineIndention {
    pending: Indention,
    indention: Indention,
}

impl LineIndention {
    fn new(pending: Indention) -> Self {
        Self { pending, indention: pending }
    }

    /// The line's prefixes and levels, then the rest of the column as [space prefixes](tag::Prefix::spaces),
    /// which stay spaces under tabs.
    /// `printer` holds the prefixes and the options the column is measured with.
    fn align_to_column(
        self,
        line_width: usize,
        pending_space: bool,
        printer: &mut Printer,
    ) -> Indention {
        let (indent_width, indent_style) =
            (printer.options.indent_width(), printer.options.indent_style());
        let nodes = &mut printer.state.prefix_nodes;
        let column =
            line_width + self.pending.width(nodes, indent_width) + usize::from(pending_space);
        let start = Indention { align: 0, align_count: 0, ..self.indention };
        let spaces = column - start.width(nodes, indent_width);
        tag::Prefix::spaces(spaces)
            .fold(start, |chain, spaces| chain.set_prefix(spaces, nodes, indent_style))
    }

    /// Indent past the line's indention, or align at the column reached when nothing precedes it.
    fn indent_from_line(
        self,
        line_width: usize,
        pending_space: bool,
        levels: u8,
        printer: &mut Printer,
    ) -> Indention {
        if line_width == 0 {
            self.align_to_column(line_width, pending_space, printer)
        } else {
            let indent_style = printer.options.indent_style();
            (0..levels).fold(self.indention, |indention, _| indention.increment_level(indent_style))
        }
    }
}

#[must_use = "FitsMeasurer must be finished."]
struct FitsMeasurer<'a, 'print> {
    state: FitsState,
    queue: FitsQueue<'a, 'print>,
    stack: FitsCallStack<'print>,
    indent_stack: FitsIndentStack<'print>,
    printer: &'print mut Printer<'a>,
    must_be_flat: bool,
    allow_fallback_breaks: bool,
    /// Copy of [PrinterState::fill_separator_mode]:
    /// the decided print mode for the separator entry following the fill item the measurement starts in.
    /// Consumed (single-shot) by the first `StartEntry` the walk sees at the printed fill's own level, see [Self::fits_element].
    fill_separator_mode: Option<PrintMode>,
    /// Number of `StartFill` tags entered during this measurement.
    /// The separator mode above only applies to entries of the fill the printer is currently printing (depth 0),
    /// not to entries of nested fills the walk enters on its own.
    fill_depth: u32,
    /// The layout of a group that tries layouts, which this measurement tests.
    layout: Option<LayoutMeasure>,
    /// How the walk measures the content of `layout`'s group, or of its
    /// nested group, while it is inside it.
    content: Option<ContentLayout>,
    /// The width of the line before `layout`'s group, or before its nested
    /// group once the walk meets it, from the end of the line's indention.
    /// `None` where that group is expanded, which allows only one of the
    /// layouts that the width orders, or keeps their order.
    line_before: Option<usize>,
    /// The column up to which the part that [orders the layouts](Tag::StartOrdersLayouts)
    /// is no wider than `line_before`, while the walk is inside it.
    narrow_end: Option<usize>,
    /// Whether the walk is inside `layout`'s group, or its nested group,
    /// measured broken: each line break inside it starts the next line.
    group_break_ahead: bool,
    /// The groups the walk is inside within the group of `group_break_ahead`.
    break_ahead_depth: usize,
    /// Whether the groups inside the group of `group_break_ahead` are measured
    /// flat, for a group that [breaks into flat lines](GroupMode::FlatLines).
    flat_groups_ahead: bool,
    /// The printer's prefix count before the measurement, which drops the prefixes it enters.
    prefix_nodes_len: usize,
}

/// The layouts of a group that [tries layouts](crate::format_element::tag::Group::with_tries_layouts),
/// in the order it tries them before it breaks.
const LAYOUTS: [(PrintMode, ContentLayout); 6] = [
    (PrintMode::Flat, ContentLayout::OneLine),
    (PrintMode::Expanded, ContentLayout::NarrowLine),
    (PrintMode::Flat, ContentLayout::FirstLine),
    (PrintMode::Expanded, ContentLayout::OneLine),
    (PrintMode::Expanded, ContentLayout::FirstLine),
    (PrintMode::Flat, ContentLayout::FirstLineBroken),
];

/// A layout that [`Printer::layouts_mode`] measures.
#[derive(Clone, Copy)]
struct LayoutMeasure {
    /// The group that tries layouts.
    group: GroupId,
    mode: PrintMode,
    content: ContentLayout,
    /// The layout of the group that [nests](crate::format_element::tag::Group::with_nests_layouts).
    nested: Option<NestedMeasure>,
}

impl LayoutMeasure {
    /// How the layout measures the content after the group `id`, where that
    /// is the group that tries layouts or the nested one.
    fn content_after(self, id: GroupId) -> Option<ContentLayout> {
        match self.nested {
            _ if self.group == id => Some(self.content),
            Some(nested) if nested.group == Some(id) => nested.layout.map(|(_, content)| content),
            _ => None,
        }
    }
}

/// A layout of a nested group that tries layouts, measured with the layout of
/// the group that nests it.
#[derive(Clone, Copy)]
struct NestedMeasure {
    /// One of [`LAYOUTS`], or `None` for the group broken.
    layout: Option<(PrintMode, ContentLayout)>,
    /// The nested group, once the walk meets it.
    group: Option<GroupId>,
}

impl NestedMeasure {
    fn mode(self) -> PrintMode {
        self.layout.map_or(PrintMode::Expanded, |(mode, _)| mode)
    }
}

/// How a layout measures the content after a group that tries layouts.
#[derive(Clone, Copy, Eq, PartialEq)]
enum ContentLayout {
    /// The whole content on one line.
    OneLine,
    /// The same, where the part of the content that
    /// [orders the layouts](Tag::StartOrdersLayouts) is no wider than the line
    /// before the group.
    NarrowLine,
    /// The content's first line, with its first operands on one line.
    FirstLine,
    /// The content's first line, with its first operands broken too.
    FirstLineBroken,
}

impl<'a, 'print> FitsMeasurer<'a, 'print> {
    fn new_flat(
        print_queue: &'print PrintQueue<'a>,
        print_stack: &'print PrintCallStack,
        print_indent_stack: &'print PrintIndentStack,
        printer: &'print mut Printer<'a>,
    ) -> Self {
        let mut measurer = Self::new(print_queue, print_stack, print_indent_stack, printer);
        measurer.must_be_flat = true;
        // Flat measurements are the fill's own pair measurements;
        // the separator-mode hint is only for measurements started while printing a fill item.
        measurer.fill_separator_mode = None;
        measurer
    }

    fn new(
        print_queue: &'print PrintQueue<'a>,
        print_stack: &'print PrintCallStack,
        print_indent_stack: &'print PrintIndentStack,
        printer: &'print mut Printer<'a>,
    ) -> Self {
        let saved_stack = std::mem::take(&mut printer.state.fits_stack);
        let saved_queue = std::mem::take(&mut printer.state.fits_queue);
        let saved_indent_stack = std::mem::take(&mut printer.state.fits_indent_stack);
        let saved_stack_tem_indent = std::mem::take(&mut printer.state.fits_stack_tem_indent);
        let saved_root_indent_stack = std::mem::take(&mut printer.state.fits_root_indent_stack);
        debug_assert_eq!(saved_stack.len(), 0);
        debug_assert_eq!(saved_queue.len(), 0);
        debug_assert_eq!(saved_indent_stack.len(), 0);
        debug_assert_eq!(saved_stack_tem_indent.len(), 0);
        debug_assert_eq!(saved_root_indent_stack.len(), 0);

        let fits_queue = FitsQueue::new(print_queue, saved_queue);
        let fits_stack = FitsCallStack::new(print_stack, saved_stack);

        let fits_indent_stack = FitsIndentStack::new(
            print_indent_stack,
            saved_indent_stack,
            saved_stack_tem_indent,
            saved_root_indent_stack,
        );

        let fits_state = FitsState {
            line_indent: printer.state.line_indent,
            // Already printed, so it counts like Prettier's `pos` even if it came from a `line`
            pending_space: printer.state.pending_space,
            pending_line_space: false,
            line_width: printer.state.line_width,
            has_line_suffix: printer.state.line_suffixes.has_pending(),
            line_suffix_after_content: false,
            skips_lines: false,
        };

        let fill_separator_mode = printer.state.fill_separator_mode;
        let prefix_nodes_len = printer.state.prefix_nodes.len();

        Self {
            state: fits_state,
            queue: fits_queue,
            stack: fits_stack,
            indent_stack: fits_indent_stack,
            must_be_flat: false,
            allow_fallback_breaks: false,
            fill_separator_mode,
            fill_depth: 0,
            layout: None,
            content: None,
            line_before: None,
            narrow_end: None,
            group_break_ahead: false,
            break_ahead_depth: 0,
            flat_groups_ahead: false,
            prefix_nodes_len,
            printer,
        }
    }

    /// Tests if it's possible to print the content of the queue up to the first hard line break
    /// or the end of the document on a single line without exceeding the line width.
    fn fits<P>(&mut self, predicate: &mut P) -> PrintResult<bool>
    where
        P: FitsEndPredicate,
    {
        while let Some(element) = self.queue.pop() {
            match self.fits_element(element)? {
                Fits::Yes => return Ok(!self.overflows()),
                Fits::No => return Ok(false),
                Fits::Maybe => {
                    // A fill entry ends but the line goes on: the measurement of the next entry
                    // counts a pending `Space` once text follows, like Prettier measuring
                    // `[content, separator, next content]` together
                    if predicate.is_end(element)? {
                        return Ok(self.fits_at_entry_end());
                    }
                }
            }
        }

        Ok(!self.overflows())
    }

    /// Like Prettier's `fits` loop head (`remainingWidth >= 0`),
    /// checked at every `Fits::Yes` exit except a fill entry boundary (see `fits`):
    /// a line that already overflows never fits, even if no text was measured.
    /// A pending `Space` counts, a pending `line` space does not.
    /// A line skipped inside a `fits_last_line` group is not measured.
    fn overflows(&self) -> bool {
        !self.state.skips_lines
            && self.state.line_width + usize::from(self.state.pending_space)
                > usize::from(self.options().print_width)
    }

    /// The check at a fill entry boundary whose line goes on (see `fits`):
    /// unlike [`Self::overflows`], a pending `Space` is left for the next entry to count.
    fn fits_at_entry_end(&self) -> bool {
        self.state.line_width <= usize::from(self.options().print_width)
    }

    /// Tests if the content of a `Fill` item fits in [PrintMode::Flat].
    ///
    /// Returns `Err` if the top element of the queue is not a [Tag::StartEntry]
    /// or if the document has any mismatching start/end tags.
    fn fill_item_fits(&mut self) -> PrintResult<bool> {
        self.fill_entry_fits(PrintMode::Flat)
    }

    /// Tests if the content of a `Fill` separator fits with `mode`.
    ///
    /// Returns `Err` if the top element of the queue is not a [Tag::StartEntry]
    /// or if the document has any mismatching start/end tags.
    fn fill_separator_fits(&mut self, mode: PrintMode) -> PrintResult<bool> {
        self.fill_entry_fits(mode)
    }

    fn fill_tail_fits(&mut self) -> PrintResult<bool> {
        // Measure attached syntax in its own mode once the last entry fits.
        self.must_be_flat = false;
        self.fits(&mut AllPredicate)
    }

    /// Tests if the elements between the [Tag::StartEntry] and [Tag::EndEntry]
    /// of a fill item or separator fits with `mode`.
    ///
    /// Returns `Err` if the queue isn't positioned at a [Tag::StartEntry] or if
    /// the matching [Tag::EndEntry] is missing.
    fn fill_entry_fits(&mut self, mode: PrintMode) -> PrintResult<bool> {
        if let Some(fits) = self.simple_fill_entry_fits(mode) {
            return Ok(fits);
        }

        let start_entry = self.queue.top();

        if !matches!(start_entry, Some(&FormatElement::Tag(Tag::StartEntry))) {
            return invalid_start_tag(TagKind::Entry, start_entry);
        }

        // Measure complete entries so the next entry starts at its printed column.
        self.stack
            .push(TagKind::Fill, self.stack.top().with_print_mode(mode).with_fits_all_lines(true));
        let mut predicate = SingleEntryPredicate::default();
        let fits = self.fits(&mut predicate)?;

        if predicate.is_done() {
            self.stack.pop(TagKind::Fill)?;
        }

        Ok(fits)
    }

    /// [`Self::fill_entry_fits`] of an entry holding a leaf alone (see [`Self::fits_leaf`]),
    /// like the words and separators of a filled paragraph: the same measurement, without the frames and the walk.
    /// `None` for any other entry.
    ///
    /// It restates the exits of [`Self::fits`] for one element: `Fits::No` ends the measurement,
    /// `Fits::Maybe` is checked at the end of the entry.
    /// `Fits::Yes` (a multi-line text when not `must_be_flat`) is left to the walk.
    /// The `StartEntry` arm of [`Self::fits_element`] is skipped too,
    /// which is fine as `fill_separator_mode` is always `None` while a fill measures its entries.
    fn simple_fill_entry_fits(&mut self, mode: PrintMode) -> Option<bool> {
        debug_assert!(self.fill_separator_mode.is_none());
        if !self.must_be_flat {
            return None;
        }
        let element = self.queue.single_element_entry()?;
        let fits = self.fits_leaf(element, mode)?;
        self.queue.skip_single_element_entry();
        Some(fits == Fits::Maybe && self.fits_at_entry_end())
    }

    /// Measures an element that needs nothing but the print mode:
    /// a text, or a soft line measured flat.
    /// Returns `None` for any other element, left to [`Self::fits_element`].
    #[inline(always)]
    fn fits_leaf(&mut self, element: &'a FormatElement, mode: PrintMode) -> Option<Fits> {
        match element {
            FormatElement::Token { text } => Some(self.fits_text(Text::Token(text))),
            FormatElement::Text { text, width } => {
                Some(self.fits_text(Text::Text { text, width: *width }))
            }
            FormatElement::Line(LineMode::SoftOrSpace) if mode.is_flat() => {
                self.state.pending_line_space = true;
                Some(Fits::Maybe)
            }
            FormatElement::Line(LineMode::Soft) if mode.is_flat() => Some(Fits::Maybe),
            _ => None,
        }
    }

    /// Tests if the passed element fits on the current line or not.
    // LLVM considers this dispatcher too large to inline heuristically, but the fitting loop calls
    // it for every visited format element.
    #[inline(always)]
    fn fits_element(&mut self, element: &'a FormatElement) -> PrintResult<Fits> {
        use Tag::{
            EndAlign, EndAlignToColumn, EndConditionalContent, EndDedent, EndEntry, EndFill,
            EndGroup, EndIndent, EndIndentFromLine, EndIndentIfGroupBreaks, EndLineSuffix,
            EndMarkAsRoot, EndPrefix, StartAlign, StartAlignToColumn, StartConditionalContent,
            StartDedent, StartEntry, StartFill, StartGroup, StartIndent, StartIndentFromLine,
            StartIndentIfGroupBreaks, StartLineSuffix, StartMarkAsRoot, StartPrefix,
        };

        let args = self.stack.top();

        match element {
            FormatElement::Space => {
                if self.state.line_width > 0 {
                    self.state.pending_space = true;
                }
            }
            // A text, or a soft line measured flat, is measured by `fits_leaf`
            FormatElement::Token { .. } | FormatElement::Text { .. } => {
                return Ok(self.fits_leaf(element, args.mode()).unwrap_or(Fits::Yes));
            }
            FormatElement::Line(line_mode) => {
                if let Some(fits) = self.fits_leaf(element, args.mode()) {
                    return Ok(fits);
                }
                if args.mode().is_flat() {
                    if self.content == Some(ContentLayout::OneLine) {
                        return Ok(Fits::No);
                    }
                    match line_mode {
                        LineMode::Hard
                        | LineMode::HardWithoutExpand
                        | LineMode::Empty
                        | LineMode::ExactLineBreaks(_)
                            if args.fits_all_lines() =>
                        {
                            // The measurement goes on past the line it ends, so check that line here
                            if self.overflows() {
                                return Ok(Fits::No);
                            }
                            self.start_line(self.indent_stack.indention());
                        }
                        LineMode::Literal if args.fits_all_lines() => {
                            // A literal line keeps pending whitespace, and the next line starts at
                            // the root indent.
                            if self.fits_text(Text::Token("")) == Fits::No {
                                return Ok(Fits::No);
                            }
                            self.state.line_width = 0;
                            self.state.line_indent = LineIndention::new(self.indent_stack.root());
                            return Ok(self.fits_text(Text::Token("")));
                        }
                        // A hard, empty or literal line (soft lines are leaves)
                        _ => {
                            // Even in flat mode, content that _directly_ contains a hard or empty
                            // line is considered to fit when a hard break is reached, since that
                            // break is always going to exist, regardless of the print mode.
                            // This is particularly important for `Fill` entries, where _ungrouped_
                            // content that contains hard breaks shouldn't force the surrounding
                            // elements to also expand. Example:
                            //   [
                            //     -1, -2, 3
                            //     // leading comment
                            //     -4, -5, -6
                            //   ]
                            // Here, `-4` contains a hardline because of the leading comment, but that
                            // doesn't cause the element (`-4`) nor the separator (`,`) to print in
                            // expanded mode, allowing the rest of the elements to fill in. If this
                            // _did_ respect `must_be_flat` and returned `Fits::No` instead, the result
                            // would put the `-4` on its own line, which is not preferable (at least,
                            // it doesn't match Prettier):
                            //   [
                            //     -1, -2, 3
                            //     // leading comment
                            //     -4,
                            //     -5, -6
                            //   ]
                            // The perception here is that most comments inline for fills are used to
                            // separate _groups_ rather than to single out an individual element.
                            //
                            // The alternative case is when the fill entry is grouped, in which case
                            // this fit returns `Yes`, but the parent group is already known to
                            // expand _because_ of this hard line, and so the fill entry and separator
                            // are automatically printed in expanded mode anyway, and this fit check
                            // has no bearing on that (so it doesn't need to care about flat or not):
                            //   <div>
                            //     <span a b>
                            //       <Foo />
                            //     </span>{" "}
                            //     ({variable})
                            //   </div>
                            // Here the `<span>...</span>` _is_ grouped and contains a hardline, so it
                            // is known to break and _not_ fit already because the check is performed
                            // on the group. But within the group itself, the content with hardlines
                            // (the `\n<Foo />\n`) _does_ fit, for the same logic in the first case.
                            return Ok(Fits::Yes);
                        }
                    }
                } else {
                    // Reachable if the restQueue contains an element with mode expanded because Expanded
                    // is what the mode's initialized to by default
                    // This means, the printer is outside of the current element at this point and any
                    // line break should be printed as regular line break -> Fits
                    if self.group_break_ahead {
                        // A line break of the group that tries layouts: the measurement goes on
                        // past it, to its content.
                        if self.overflows() {
                            return Ok(Fits::No);
                        }
                        self.state.has_line_suffix = false;
                        self.state.line_suffix_after_content = false;
                        self.start_line(self.indent_stack.indention());
                        return Ok(Fits::Maybe);
                    }
                    if !args.fits_last_line() {
                        return Ok(Fits::Yes);
                    }
                    // The measurement goes on past the line it ends, so check that line here
                    if self.overflows() {
                        return Ok(Fits::No);
                    }
                    self.state.has_line_suffix = false;
                    self.state.line_suffix_after_content = false;
                    let indent = if *line_mode == LineMode::Literal {
                        self.indent_stack.root()
                    } else {
                        self.indent_stack.indention()
                    };
                    self.skip_line(indent);
                }
            }

            FormatElement::LineSuffixBoundary => {
                if self.state.has_line_suffix {
                    if !args.mode().is_flat() && self.state.line_suffix_after_content {
                        // No break in the measured content can print the suffix sooner, and it
                        // ends the line here as a hard break does.
                        return self.fits_element(&FormatElement::Line(LineMode::Hard));
                    }
                    if !self.state.skips_lines {
                        // The boundary will end the current line even without a fallback break.
                        return Ok(if self.allow_fallback_breaks { Fits::Yes } else { Fits::No });
                    }
                    // The pending suffix prints here, followed by a line break.
                    self.state.has_line_suffix = false;
                    self.state.line_suffix_after_content = false;
                    self.skip_line(self.indent_stack.indention());
                }
            }

            FormatElement::ExpandParent => {
                if self.must_be_flat || self.content == Some(ContentLayout::OneLine) {
                    return Ok(Fits::No);
                }
            }

            FormatElement::LineIndent => {
                self.measure_pending_indention_and_space();
                self.state.line_width += self
                    .indent_stack
                    .indention()
                    .width(&self.printer.state.prefix_nodes, self.options().indent_width());
                if self.overflows() {
                    return Ok(Fits::No);
                }
            }

            FormatElement::BestFitting(best_fitting) => {
                let slice = match args.mode() {
                    PrintMode::Flat => best_fitting.most_flat(),
                    PrintMode::Expanded => best_fitting.most_expanded(),
                };

                if !matches!(slice.first(), Some(FormatElement::Tag(Tag::StartEntry))) {
                    return invalid_start_tag(TagKind::Entry, slice.first());
                }

                self.queue.extend_back(slice);
            }

            FormatElement::Interned(content) => self.queue.extend_back(content),

            FormatElement::Tag(StartIndent) => {
                self.indent_stack.indent(self.options().indent_style());
                self.stack.push(TagKind::Indent, args);
            }

            FormatElement::Tag(StartDedent(mode)) => {
                match mode {
                    DedentMode::Level => self.indent_stack.start_dedent(),
                    DedentMode::Root => self.indent_stack.reset_indent(),
                }
                self.stack.push(TagKind::Dedent, args);
            }

            FormatElement::Tag(StartAlign(align)) => {
                self.indent_stack.align(align.count());
                self.stack.push(TagKind::Align, args);
            }

            FormatElement::Tag(StartAlignToColumn) => {
                self.indent_stack.push(self.state.line_indent.align_to_column(
                    self.state.line_width,
                    self.state.pending_space || self.state.pending_line_space,
                    self.printer,
                ));
                self.stack.push(TagKind::AlignToColumn, args);
            }

            FormatElement::Tag(StartIndentFromLine(levels)) => {
                self.indent_stack.push(self.state.line_indent.indent_from_line(
                    self.state.line_width,
                    self.state.pending_space || self.state.pending_line_space,
                    *levels,
                    self.printer,
                ));
                self.stack.push(TagKind::IndentFromLine, args);
            }

            FormatElement::Tag(StartPrefix(prefix)) => {
                self.indent_stack.prefix(
                    *prefix,
                    &mut self.printer.state.prefix_nodes,
                    self.printer.options.indent_style(),
                );
                self.stack.push(TagKind::Prefix, args);
            }

            FormatElement::Tag(StartGroup(group)) => {
                // Measured expanded, a group's mode still decides a layout's measurement and a fallback's mode
                if !group.is_computed() {
                    self.printer.state.analyzer.analyze_group(
                        group,
                        self.queue.current(),
                        self.queue.rest(),
                    );
                }

                if let Some(nested) = self.unmet_nested_group(group) {
                    nested.group = group.id();
                    let nested = *nested;
                    // An expanded group takes only the layouts that break it.
                    if nested.mode().is_flat() && !group.mode().is_flat() {
                        return Ok(Fits::No);
                    }
                    let is_ordered = group.mode().is_flat() && !group.keeps_order();
                    self.line_before = is_ordered.then(|| self.line_past_indention());
                    self.group_break_ahead = nested.layout.is_some() && nested.mode().is_expanded();
                    self.break_ahead_depth = 0;
                    if let Some(id) = group.id() {
                        self.group_modes_mut().insert_print_mode(id, nested.mode());
                    }
                    self.stack.push(TagKind::Group, args.with_print_mode(nested.mode()));
                    return Ok(Fits::Maybe);
                }
                let flat_ahead = self.flat_groups_ahead && self.group_break_ahead;
                if (self.must_be_flat || flat_ahead || self.content == Some(ContentLayout::OneLine))
                    && !group.mode().is_flat()
                {
                    return Ok(Fits::No);
                }
                if group.mode() == GroupMode::FlatLines
                    && args.mode().is_expanded()
                    && !self.group_break_ahead
                    && let Some(content) = self.content
                {
                    // A layout that keeps first operands on one line measures the group
                    // broken, through each of its lines; one that breaks them measures
                    // the content as without the group.
                    let broken = content == ContentLayout::FirstLine;
                    if let Some(id) = group.id() {
                        let mode = if broken { PrintMode::Expanded } else { PrintMode::Flat };
                        self.group_modes_mut().insert_print_mode(id, mode);
                    }
                    self.group_break_ahead = broken;
                    self.flat_groups_ahead = broken;
                    self.break_ahead_depth = 0;
                    let args = if broken {
                        args.with_fits_all_lines(false).with_fits_last_line(false)
                    } else {
                        args
                    };
                    self.stack.push(TagKind::Group, args);
                    return Ok(Fits::Maybe);
                }

                let group_mode = match group.mode() {
                    _ if flat_ahead => PrintMode::Flat,
                    mode if mode.is_flat()
                        && group.first_operand()
                        && self.content == Some(ContentLayout::FirstLine) =>
                    {
                        PrintMode::Flat
                    }
                    GroupMode::MeasureFlat | GroupMode::FirstFallback
                        if !self.allow_fallback_breaks =>
                    {
                        PrintMode::Flat
                    }
                    GroupMode::LastResort => PrintMode::Flat,
                    GroupMode::Flat
                    | GroupMode::MeasureFlat
                    | GroupMode::FirstFallback
                    | GroupMode::FlatLines => args.mode(),
                    GroupMode::Expand | GroupMode::Propagated | GroupMode::ExpandAlone => {
                        PrintMode::Expanded
                    }
                };

                if let Some(id) = group.id() {
                    self.group_modes_mut().insert_print_mode(id, group_mode);
                }

                // A layout measurement walks each group: it measures the content of the group trying
                // layouts in the layout's mode, and looks for the group nested in it
                if group_mode.is_flat()
                    && self.layout.is_none()
                    && let Some((flat, len)) = flat_in_place(group, self.queue.current())
                    && let Some(fits) = self.skip_flat_group(flat, len)
                {
                    return Ok(fits);
                }

                self.stack.push(
                    TagKind::Group,
                    args.with_print_mode(group_mode)
                        .with_fits_all_lines(group.fits_all_lines())
                        .with_fits_last_line(group.fits_last_line()),
                );
                if self.group_break_ahead {
                    self.break_ahead_depth += 1;
                }
            }

            FormatElement::Tag(StartConditionalContent(condition)) => {
                let group_mode = match condition.group_id {
                    None => args.mode(),
                    Some(group_id) => {
                        self.group_modes().get_print_mode(group_id).unwrap_or_else(|| args.mode())
                    }
                };

                if group_mode == condition.mode {
                    self.stack.push(TagKind::ConditionalContent, args);
                } else {
                    self.queue.skip_content(TagKind::ConditionalContent);
                }
            }

            FormatElement::Tag(StartIndentIfGroupBreaks(id, align)) => {
                let group_mode =
                    self.group_modes().get_print_mode(*id).unwrap_or_else(|| args.mode());
                // The content of the group that tries layouts, measured as the layout says.
                let content = self.layout.and_then(|layout| layout.content_after(*id));
                let args = match content {
                    Some(ContentLayout::OneLine | ContentLayout::NarrowLine) => {
                        self.content = Some(ContentLayout::OneLine);
                        args.with_print_mode(PrintMode::Flat)
                    }
                    Some(content) => {
                        self.content = Some(content);
                        args.with_print_mode(PrintMode::Expanded)
                    }
                    None => args,
                };

                let indented = group_mode == PrintMode::Expanded;
                if indented {
                    match align {
                        Some(count) => self.indent_stack.align(*count),
                        None => self.indent_stack.indent(self.options().indent_style()),
                    }
                }
                self.stack.push(TagKind::IndentIfGroupBreaks, args.with_indented(indented));
            }

            FormatElement::Tag(StartLineSuffix) => {
                self.queue.skip_content(TagKind::LineSuffix);
                if !self.state.has_line_suffix {
                    self.state.line_suffix_after_content = !args.mode().is_flat();
                }
                self.state.has_line_suffix = true;
            }

            FormatElement::Tag(tag @ StartFill) => {
                self.fill_depth += 1;
                self.stack.push(tag.kind(), args);
            }
            FormatElement::Tag(tag @ EndFill) => {
                if self.fill_depth == 0 {
                    // The walk left the fill whose item is currently being printed (the item was the last entry);
                    // the printer's separator-mode hint no longer applies.
                    self.fill_separator_mode = None;
                } else {
                    self.fill_depth -= 1;
                }
                self.stack.pop(tag.kind())?;
            }
            FormatElement::Tag(tag @ Tag::StartLabelled(_)) => {
                self.stack.push(tag.kind(), args);
            }
            FormatElement::Tag(tag @ Tag::StartOrdersLayouts(id, uncounted)) => {
                if self.orders_measured_layout(*id) {
                    self.measure_pending_indention_and_space();
                    self.narrow_end = self
                        .line_before
                        .map(|line| self.state.line_width + line + *uncounted as usize);
                }
                self.stack.push(tag.kind(), args);
            }
            FormatElement::Tag(tag @ Tag::EndOrdersLayouts(id)) => {
                self.stack.pop(tag.kind())?;
                if self.orders_measured_layout(*id)
                    && self.narrow_end.take().is_some_and(|end| self.state.line_width > end)
                {
                    return Ok(Fits::No);
                }
            }
            FormatElement::Tag(tag @ StartEntry) => {
                // A `StartEntry` seen while the top frame is the printed fill's own frame
                // (depth 0; the walk started inside the item, so its `EndEntry` has popped back to it)
                // is the first entry after that item:
                // its separator. Measure it with the print mode the printer has already decided for it,
                // exactly as it is going to be printed (single-shot, see [PrinterState::fill_separator_mode]).
                let args = if let Some(mode) = self.fill_separator_mode
                    && self.fill_depth == 0
                    && self.stack.top_kind() == Some(TagKind::Fill)
                {
                    self.fill_separator_mode = None;
                    args.with_print_mode(mode)
                } else {
                    args
                };
                self.stack.push(tag.kind(), args);
            }
            FormatElement::Tag(EndGroup) => {
                let group_args = self.stack.pop(TagKind::Group)?;
                if self.group_break_ahead {
                    // The walk leaves the group that tries layouts once it is not inside a group
                    // within it.
                    if let Some(depth) = self.break_ahead_depth.checked_sub(1) {
                        self.break_ahead_depth = depth;
                    } else {
                        self.group_break_ahead = false;
                        self.flat_groups_ahead = false;
                    }
                }
                // The group's last line continues after it.
                if group_args.fits_last_line() && !self.stack.top().fits_last_line() {
                    self.state.skips_lines = false;
                    if self.overflows() {
                        return Ok(Fits::No);
                    }
                }
            }
            FormatElement::Tag(tag @ (Tag::EndLabelled | EndEntry | EndConditionalContent)) => {
                self.stack.pop(tag.kind())?;
            }
            FormatElement::Tag(tag @ EndIndentIfGroupBreaks(group_id)) => {
                if let Some(layout) = self.layout {
                    if layout.group == *group_id {
                        self.content = None;
                    } else if layout.nested.is_some_and(|nested| nested.group == Some(*group_id)) {
                        self.content = Some(layout.content);
                    }
                }
                // Undoes what the start tag did: the group's mode now may differ
                if self.stack.pop(tag.kind())?.indented() {
                    self.indent_stack.pop();
                }
            }
            // A skipped suffix hides its end, so `EndLineSuffix` closes a flushed
            // suffix whose content holds a group.
            FormatElement::Tag(
                tag @ (EndIndent | EndAlign | EndAlignToColumn | EndIndentFromLine | EndPrefix
                | EndLineSuffix),
            ) => {
                self.stack.pop(tag.kind())?;
                self.indent_stack.pop();
            }
            FormatElement::Tag(StartMarkAsRoot) => {
                self.indent_stack.mark_root();
                self.stack.push(TagKind::MarkAsRoot, args);
            }
            FormatElement::Tag(tag @ EndMarkAsRoot) => {
                self.stack.pop(tag.kind())?;
                self.indent_stack.end_mark_root();
            }
            FormatElement::Tag(tag @ EndDedent(mode)) => {
                if matches!(mode, DedentMode::Level) {
                    self.indent_stack.end_dedent();
                }
                self.stack.pop(tag.kind())?;
            }
        }

        Ok(Fits::Maybe)
    }

    /// Measures the content of a group printed flat, which the queue starts with, by its flat summary,
    /// and skips it up to and including its end tag.
    /// `None` for a group holding a group with an id: nothing is skipped, and the caller measures it element by element.
    fn skip_flat_group(&mut self, flat: Flat, len: usize) -> Option<Fits> {
        // Walked, the measurement notes the mode of each group with an id in it (for the conditional content after it)
        if flat.nested_ids() {
            return None;
        }

        if flat.lead_space() && self.state.line_width > 0 {
            self.state.pending_space = true;
        }
        if flat.lead_line() {
            self.state.pending_line_space = true;
        }
        let mut fits = Fits::Maybe;
        if flat.width() > 0 {
            // Its texts as one
            fits = self.fits_text(Text::Text { text: "", width: TextWidth::single(flat.width()) });
            if fits == Fits::Maybe {
                self.state.pending_space = flat.trail_space();
                self.state.pending_line_space = flat.trail_line();
            }
        }
        self.queue.skip(len + 1);
        Some(fits)
    }

    /// The layout of the nested group when `group` is it: the first group
    /// that tries layouts inside the content of `layout`'s group.
    fn unmet_nested_group(&mut self, group: &tag::Group) -> Option<&mut NestedMeasure> {
        if !group.tries_layouts() || self.content.is_none() {
            return None;
        }
        self.layout
            .as_mut()
            .and_then(|layout| layout.nested.as_mut())
            .filter(|nested| nested.group.is_none())
    }

    /// Whether the content that orders the layouts of the group `id` decides
    /// the layout this measurement tests.
    fn orders_measured_layout(&self, id: GroupId) -> bool {
        self.layout
            .is_some_and(|layout| layout.content_after(id) == Some(ContentLayout::NarrowLine))
    }

    /// The width of the line so far, from the end of its indention.
    fn line_past_indention(&self) -> usize {
        let indention = self.state.line_indent.indention;
        let indention =
            indention.width(&self.printer.state.prefix_nodes, self.options().indent_width());
        self.state.line_width.saturating_sub(indention)
    }

    /// Measures the pending indention and space, which printed content materializes.
    fn measure_pending_indention_and_space(&mut self) {
        let indent = std::mem::take(&mut self.state.line_indent.pending);
        self.state.line_width +=
            indent.width(&self.printer.state.prefix_nodes, self.options().indent_width());

        if std::mem::take(&mut self.state.pending_space)
            | std::mem::take(&mut self.state.pending_line_space)
        {
            self.state.line_width += 1;
        }
    }

    fn fits_text(&mut self, text: Text) -> Fits {
        self.measure_pending_indention_and_space();

        match text {
            Text::Token(text) => {
                self.state.line_width += text.len();
            }
            Text::Text { text, width } => {
                self.state.line_width += width.value() as usize;

                if width.is_multiline() {
                    if self.state.skips_lines {
                        let last_line = &text[text.rfind('\n').map_or(0, |end| end + 1)..];
                        self.state.line_width =
                            TextWidth::from_text(last_line, self.options().indent_width()).value()
                                as usize;
                        self.state.line_indent = LineIndention::default();
                        return Fits::Maybe;
                    }
                    // The width is checked at the `Fits::Yes` exit, see `overflows`
                    return Fits::from(
                        !self.must_be_flat && self.content != Some(ContentLayout::OneLine),
                    );
                }
            }
        }

        if self.overflows() {
            return Fits::No;
        }

        Fits::Maybe
    }

    /// Starts a measured line at `indent`.
    fn start_line(&mut self, indent: Indention) {
        self.state.line_width = 0;
        self.state.pending_space = false;
        self.state.pending_line_space = false;
        self.state.line_indent = LineIndention::new(indent);
    }

    /// Starts a line that counts only if the `fits_last_line` group ends on it.
    fn skip_line(&mut self, indent: Indention) {
        self.state.skips_lines = true;
        self.start_line(indent);
    }

    fn finish(self) {
        let mut queue = self.queue.finish();
        queue.clear();
        self.printer.state.fits_queue = queue;

        let mut stack = self.stack.finish();
        stack.clear();
        self.printer.state.fits_stack = stack;

        let (mut indent_stack, mut history_stack, mut root_indent_stack) =
            self.indent_stack.finish();
        indent_stack.clear();
        self.printer.state.fits_indent_stack = indent_stack;
        history_stack.clear();
        self.printer.state.fits_stack_tem_indent = history_stack;
        root_indent_stack.clear();
        self.printer.state.fits_root_indent_stack = root_indent_stack;
        // The prefixes the measurement entered are gone with its indent stack
        self.printer.state.prefix_nodes.truncate(self.prefix_nodes_len);
    }

    fn options(&self) -> &PrinterOptions {
        &self.printer.options
    }

    fn group_modes(&self) -> &GroupModes {
        &self.printer.state.group_modes
    }

    fn group_modes_mut(&mut self) -> &mut GroupModes {
        &mut self.printer.state.group_modes
    }
}

#[cold]
fn invalid_end_tag<R>(end_tag: TagKind, start_tag: Option<TagKind>) -> PrintResult<R> {
    Err(PrintError::InvalidDocument(match start_tag {
        None => InvalidDocumentError::StartTagMissing { kind: end_tag },
        Some(kind) => {
            InvalidDocumentError::StartEndTagMismatch { start_kind: end_tag, end_kind: kind }
        }
    }))
}

#[cold]
fn invalid_start_tag<R>(expected: TagKind, actual: Option<&FormatElement>) -> PrintResult<R> {
    let start = match actual {
        None => ActualStart::EndOfDocument,
        Some(FormatElement::Tag(tag)) => {
            if tag.is_start() {
                ActualStart::Start(tag.kind())
            } else {
                ActualStart::End(tag.kind())
            }
        }
        Some(_) => ActualStart::Content,
    };

    Err(PrintError::InvalidDocument(InvalidDocumentError::ExpectedStart {
        actual: start,
        expected_start: expected,
    }))
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum Fits {
    // Element fits
    Yes,
    // Element doesn't fit
    No,
    // Element may fit, depends on the elements following it
    Maybe,
}

impl From<bool> for Fits {
    fn from(value: bool) -> Self {
        if value { Fits::Yes } else { Fits::No }
    }
}

/// State used when measuring if a group fits on a single line
#[derive(Debug)]
struct FitsState {
    line_indent: LineIndention,
    /// A `Space`: like Prettier's `" "`, it counts even if no text follows it.
    pending_space: bool,
    /// A flat `soft_line_break_or_space`: like Prettier's `line`, it counts only once text follows it.
    pending_line_space: bool,
    has_line_suffix: bool,
    /// Whether the pending line suffix was queued past the measured content, in expanded mode.
    line_suffix_after_content: bool,
    line_width: usize,
    /// Past the first line of a `fits_last_line` group, where only its last line is measured.
    skips_lines: bool,
}

#[derive(Copy, Clone, Debug)]
enum Text<'a> {
    /// ASCII only text that contains no line breaks or tab characters.
    Token(&'a str),
    /// Arbitrary text. May contain `\n` line breaks, tab characters, or unicode characters.
    Text { text: &'a str, width: TextWidth },
}

#[cfg(test)]
mod tests {
    use robusta_allocator::{Allocator, Vec as ArenaVec};

    use crate::{
        BestFittingElement, Document, Format, FormatElement, FormatState, Formatter, GroupId,
        GroupMode, IndentStyle, LineEnding, LineMode, Printed, Printer, PrinterOptions,
        SimpleFormatContext, TagKind, best_fitting,
        builders::{
            align, align_if_group_breaks, align_to_column, best_fitting_variant, block_indent,
            dedent, dedent_to_root, empty_line, exact_line_breaks, expand_parent, group,
            hard_line_break, if_group_breaks, if_group_fits_on_line, indent, indent_from_line,
            indent_if_group_breaks, line_indent, line_suffix, literal_line_break, mark_as_root,
            prefix_align, soft_block_indent, soft_line_break, soft_line_break_or_space, space,
            text, token,
        },
        format_args,
        format_element::{
            Interned, PrintMode,
            flat::{FlatTag, without_summaries},
            tag::{Align, Condition, DedentMode, Group, LabelId, Prefix, Tag},
        },
        printer::PrintWidth,
        write,
    };

    /// Test-only context type alias.
    type TestContext<'a> = SimpleFormatContext<'a>;

    fn format_simple<'a, F>(allocator: &'a Allocator, root: &F) -> Printed
    where
        F: Format<'a, TestContext<'a>>,
    {
        format_simple_with_options(
            allocator,
            root,
            PrinterOptions {
                indent_style: IndentStyle::Space,
                indent_width: 2.try_into().unwrap(),
                line_ending: LineEnding::Lf,
                ..PrinterOptions::default()
            },
        )
    }

    /// A print width of 8, for the tests that need a narrow line.
    fn narrow_options() -> PrinterOptions {
        PrinterOptions {
            print_width: PrintWidth::new(8),
            indent_style: IndentStyle::Space,
            indent_width: 2.try_into().unwrap(),
            line_ending: LineEnding::Lf,
        }
    }

    fn format_simple_with_options<'a, F>(
        allocator: &'a Allocator,
        root: &F,
        options: PrinterOptions,
    ) -> Printed
    where
        F: Format<'a, TestContext<'a>>,
    {
        let context = SimpleFormatContext::default();
        let mut state = FormatState::new(context, allocator);
        let mut buffer = Formatter::new(&mut state);
        root.fmt(&mut buffer);

        let elements = buffer.into_vec();
        print_both_ways(&Document::new(elements), options)
    }

    /// Prints `document`, and checks the fast path of a group with a flat summary (the fits skip):
    /// printed again element by element, the output is the same.
    fn print_both_ways(document: &Document<'_>, options: PrinterOptions) -> Printed {
        let printed = Printer::with_capacity(0, options.clone())
            .print(document)
            .expect("Document to be valid");
        let walked = without_summaries(|| Printer::with_capacity(0, options).print(document))
            .expect("Document to be valid without flat summaries");
        assert_eq!(
            printed.as_code(),
            walked.as_code(),
            "printed differently by the flat summaries"
        );
        printed
    }

    #[test]
    fn it_prints_a_group_on_a_single_line_if_it_fits() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &FormatArrayElements {
                items: vec![&token("\"a\""), &token("\"b\""), &token("\"c\""), &token("\"d\"")],
            },
        );

        assert_eq!(r#"["a", "b", "c", "d"]"#, result.as_code());
    }

    #[test]
    fn labels_preserve_group_layout_and_line_suffixes() {
        use crate::{Label, LabelId, builders::labelled};

        #[derive(Copy, Clone)]
        struct TestLabel;
        impl Label for TestLabel {
            fn id(&self) -> u32 {
                u32::MAX
            }

            fn debug_name(&self) -> &'static str {
                "TestLabel"
            }
        }

        struct Content;
        impl<'a> Format<'a, TestContext<'a>> for Content {
            fn fmt(&self, f: &mut crate::Formatter<'_, 'a, TestContext<'a>>) {
                let label = LabelId::of(TestLabel);
                write!(
                    f,
                    [
                        group(&format_args!(
                            token("alpha"),
                            soft_line_break_or_space(),
                            labelled(label, &token("beta"))
                        )),
                        line_suffix(&token(" // tail")),
                        hard_line_break()
                    ]
                );
            }
        }

        let allocator = Allocator::new();
        let label = LabelId::of(TestLabel);
        for width in [5, 80] {
            let options =
                PrinterOptions { print_width: PrintWidth::new(width), ..PrinterOptions::default() };
            let content = Content;
            let plain = format_simple_with_options(&allocator, &content, options.clone());
            let marked =
                format_simple_with_options(&allocator, &labelled(label, &content), options);
            assert_eq!(marked.as_code(), plain.as_code());
            assert!(marked.as_code().ends_with("beta // tail\n"));
        }

        let mut state = FormatState::new(SimpleFormatContext::default(), &allocator);
        let mut buffer = Formatter::new(&mut state);
        write!(buffer, [labelled(label, &token("x"))]);
        let document = Document::new(buffer.into_vec());
        assert!(document.display("").to_string().contains("TestLabel"));
    }

    #[test]
    fn it_tracks_the_indent_for_each_token() {
        let allocator = Allocator::default();
        let formatted = format_simple(
            &allocator,
            &format_args!(
                token("a"),
                soft_block_indent(&format_args!(
                    token("b"),
                    soft_block_indent(&format_args!(
                        token("c"),
                        soft_block_indent(
                            &format_args!(token("d"), soft_line_break(), token("d"),)
                        ),
                        token("c"),
                    )),
                    token("b"),
                )),
                token("a")
            ),
        );

        assert_eq!(
            r"a
  b
    c
      d
      d
    c
  b
a",
            formatted.as_code()
        );
    }

    #[test]
    fn hard_line_break_keeps_the_spaces_a_text_ends_with() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(text("a  "), hard_line_break(), text("b\t"), empty_line(), token("c")),
        );

        assert_eq!("a  \nb\t\n\nc", result.as_code());
    }

    // The expected outputs of the `literal_line_break` / `mark_as_root` tests below are
    // verified against Prettier's doc printer (`printDocToString`) with the equivalent
    // `literallineWithoutBreakParent` / `markAsRoot` / `dedentToRoot` documents.

    #[test]
    fn literal_line_break_prints_at_column_zero_without_trimming() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(
                token("a"),
                indent(&format_args!(
                    hard_line_break(),
                    token("b "),
                    literal_line_break(),
                    token("c")
                )),
                hard_line_break(),
                token("d")
            ),
        );

        // The trailing space after `b` is preserved and `c` starts at column 0.
        assert_eq!("a\n  b \nc\nd", result.as_code());
    }

    #[test]
    fn literal_line_break_always_prints_the_newline() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(token("a"), literal_line_break(), literal_line_break(), token("b")),
        );

        // Unlike `hard_line_break`, consecutive literal lines are not collapsed.
        assert_eq!("a\n\nb", result.as_code());
    }

    #[test]
    fn literal_line_break_returns_to_marked_root() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(
                token("k:"),
                align(
                    2,
                    &format_args!(
                        hard_line_break(),
                        token("line1"),
                        mark_as_root(&literal_line_break()),
                        token("line2")
                    )
                ),
                hard_line_break(),
                token("z")
            ),
        );

        // Without `mark_as_root`, `line2` would start at column 0.
        assert_eq!("k:\n  line1\n  line2\nz", result.as_code());
    }

    #[test]
    fn literal_line_break_expands_the_enclosing_group() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &group(&format_args!(
                token("<"),
                soft_line_break(),
                token("a"),
                literal_line_break(),
                token("b"),
                soft_line_break(),
                token(">")
            )),
        );

        assert_eq!("<\na\nb\n>", result.as_code());
    }

    #[test]
    fn literal_line_break_flushes_line_suffixes() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(
                token("a"),
                line_suffix(&token(" // c")),
                literal_line_break(),
                token("b")
            ),
        );

        assert_eq!("a // c\nb", result.as_code());
    }

    #[test]
    fn line_suffix_boundary_breaks_only_groups_that_could_print_the_suffix_sooner() {
        use crate::builders::line_suffix_boundary;

        let allocator = Allocator::default();
        let print = |suffix_first| {
            format_simple(
                &allocator,
                &test_format_with(|f| {
                    if suffix_first {
                        write!(f, [token("x"), line_suffix(&token(" // c"))]);
                    }
                    write!(
                        f,
                        [group(&format_args!(token("a"), soft_line_break_or_space(), token("b")))]
                    );
                    if !suffix_first {
                        write!(f, [token(";"), line_suffix(&token(" // c"))]);
                    }
                    write!(f, [line_suffix_boundary(), token("/* d */")]);
                }),
            )
            .as_code()
            .to_string()
        };

        // Queued after the group, the suffix prints at the boundary however the group breaks.
        assert_eq!(print(false), "a b; // c\n/* d */");
        // Pending before the group, the suffix prints sooner at the group's line break.
        assert_eq!(print(true), "xa // c\nb/* d */");
    }

    #[test]
    fn dedent_to_root_returns_to_marked_root() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(
                token("k:"),
                align(
                    2,
                    &mark_as_root(&format_args!(
                        hard_line_break(),
                        token("a"),
                        indent(&format_args!(
                            hard_line_break(),
                            token("deep"),
                            dedent_to_root(&format_args!(hard_line_break(), token("back")))
                        ))
                    ))
                )
            ),
        );

        // `dedent_to_root` returns to the `mark_as_root` indention (column 2), not column 0.
        assert_eq!("k:\n  a\n    deep\n  back", result.as_code());
    }

    #[test]
    fn a_group_after_a_flat_multiline_text_is_measured_again() {
        let allocator = Allocator::default();
        let long = "b".repeat(100);
        let result = format_simple(
            &allocator,
            &group(&format_args!(
                token("["),
                text("x\ny").without_expand_parent(),
                token(", "),
                group(&format_args!(token("["), soft_block_indent(&text(&long)), token("]"))),
                token("]")
            )),
        );

        // The outer group fits up to the newline, the inner one does not after it
        assert_eq!(format!("[x\ny, [\n  {long}\n]]"), result.as_code());
    }

    #[test]
    fn a_group_after_a_flat_multiline_text_entry_is_measured_again() {
        // Same as above, with the text alone in an entry (`print_entry` prints it without the walk)
        let allocator = Allocator::default();
        let long = "b".repeat(100);
        let content = test_format_with(|f| {
            write!(
                f,
                [group(&format_args!(
                    token("["),
                    best_fitting![text("x\ny").without_expand_parent(), token("never chosen")],
                    token(", "),
                    group(&format_args!(token("["), soft_block_indent(&text(&long)), token("]"))),
                    token("]")
                ))]
            );
        });
        let result = format_simple(&allocator, &content);

        assert_eq!(format!("[x\ny, [\n  {long}\n]]"), result.as_code());
    }

    /// Composes the document shape of Prettier's YAML block scalar printing
    /// (`language-yaml/print/block.js`): content indented via `align`,
    /// line boundaries as `mark_as_root(&literal_line_break())` so continuation lines
    /// keep the block's base indention, an empty content line as an empty line,
    /// and the keep-chomping (`|+`) trailing newline as `dedent_to_root(&literal_line_break())`.
    #[test]
    fn yaml_block_scalar_shaped_document() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(
                token("k: |+"),
                align(
                    2,
                    &format_args!(
                        hard_line_break(),
                        token("hello world"),
                        mark_as_root(&literal_line_break()),
                        empty_line(),
                        token("next"),
                        dedent_to_root(&literal_line_break())
                    )
                )
            ),
        );

        assert_eq!("k: |+\n  hello world\n\n  next\n", result.as_code());
    }

    /// Known divergence from Prettier: a hard line directly after a column-0 literal line
    /// is absorbed by the "only print a newline if the line isn't already empty" rule
    /// (Prettier prints both newlines). When a consumer needs the extra structural newline
    /// after a trailing literal line (e.g. after a keep-chomping YAML block scalar),
    /// use `empty_line()` which prints exactly one newline in this state.
    #[test]
    fn hard_line_after_column_zero_literal_line_is_absorbed() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(token("a"), literal_line_break(), hard_line_break(), token("b")),
        );
        assert_eq!("a\nb", result.as_code());

        let result = format_simple(
            &allocator,
            &format_args!(token("a"), literal_line_break(), empty_line(), token("b")),
        );
        assert_eq!("a\n\nb", result.as_code());
    }

    #[test]
    fn it_converts_line_endings() {
        let allocator = Allocator::default();
        let options = PrinterOptions {
            indent_style: IndentStyle::Tab,
            line_ending: LineEnding::Crlf,
            ..PrinterOptions::default()
        };

        let result = format_simple_with_options(
            &allocator,
            &format_args!(
                token("function main() {"),
                block_indent(&text("let x = `This is a multiline\nstring`;")),
                token("}"),
                hard_line_break()
            ),
            options,
        );

        assert_eq!(
            "function main() {\r\n\tlet x = `This is a multiline\r\nstring`;\r\n}\r\n",
            result.as_code()
        );
    }

    #[test]
    fn it_converts_line_endings_to_cr() {
        let allocator = Allocator::default();
        let options = PrinterOptions {
            indent_style: IndentStyle::Tab,
            line_ending: LineEnding::Cr,
            ..PrinterOptions::default()
        };

        let result = format_simple_with_options(
            &allocator,
            &format_args!(
                token("function main() {"),
                block_indent(&text("let x = `This is a multiline\nstring`;")),
                token("}"),
                hard_line_break()
            ),
            options,
        );

        assert_eq!(
            "function main() {\r\tlet x = `This is a multiline\rstring`;\r}\r",
            result.as_code()
        );
    }

    #[test]
    fn it_breaks_a_group_if_a_string_contains_a_newline() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &FormatArrayElements {
                items: vec![&text("`This is a string spanning\ntwo lines`"), &token("\"b\"")],
            },
        );

        assert_eq!(
            r#"[
  `This is a string spanning
two lines`,
  "b",
]"#,
            result.as_code()
        );
    }

    #[test]
    fn it_breaks_a_group_if_it_contains_a_hard_line_break() {
        let allocator = Allocator::default();
        let result =
            format_simple(&allocator, &group(&format_args!(token("a"), block_indent(&token("b")))));

        assert_eq!("a\n  b\n", result.as_code());
    }

    #[test]
    fn it_breaks_parent_groups_if_they_dont_fit_on_a_single_line() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &FormatArrayElements {
                items: vec![
                    &token("\"a\""),
                    &token("\"b\""),
                    &token("\"c\""),
                    &token("\"d\""),
                    &FormatArrayElements {
                        items: vec![
                            &token("\"0123456789\""),
                            &token("\"0123456789\""),
                            &token("\"0123456789\""),
                            &token("\"0123456789\""),
                            &token("\"0123456789\""),
                            &token("\"0123456789\""),
                        ],
                    },
                ],
            },
        );

        assert_eq!(
            r#"[
  "a",
  "b",
  "c",
  "d",
  ["0123456789", "0123456789", "0123456789", "0123456789", "0123456789", "0123456789"],
]"#,
            result.as_code()
        );
    }

    #[test]
    fn it_use_the_indent_character_specified_in_the_options() {
        let allocator = Allocator::default();
        let options = PrinterOptions {
            indent_style: IndentStyle::Tab,
            indent_width: 2.try_into().unwrap(),
            print_width: PrintWidth::new(19),
            ..PrinterOptions::default()
        };

        let result = format_simple_with_options(
            &allocator,
            &FormatArrayElements {
                items: vec![&token("'a'"), &token("'b'"), &token("'c'"), &token("'d'")],
            },
            options,
        );

        assert_eq!("[\n\t'a',\n\t\'b',\n\t\'c',\n\t'd',\n]", result.as_code());
    }

    #[test]
    fn align_before_an_indent_becomes_a_tab_under_tabs() {
        let allocator = Allocator::default();
        let inner = test_format_with(|f| {
            write!(f, [token("a"), indent(&format_args!(hard_line_break(), token("b")))]);
        });
        let options =
            PrinterOptions { indent_style: IndentStyle::Tab, ..PrinterOptions::default() };

        // Each `align` before an `indent` becomes a tab
        let result = format_simple_with_options(
            &allocator,
            &format_args!(align(2, &inner), hard_line_break(), align(2, &align(2, &inner))),
            options.clone(),
        );
        assert_eq!("a\n\t\tb\na\n\t\t\tb", result.as_code());

        // A trailing `align` stays spaces
        let result = format_simple_with_options(
            &allocator,
            &indent(&format_args!(
                hard_line_break(),
                token("a"),
                align(
                    8,
                    &format_args!(
                        hard_line_break(),
                        token("? {"),
                        block_indent(&token("b")),
                        token("}")
                    )
                )
            )),
            options.clone(),
        );
        assert_eq!("\ta\n\t        ? {\n\t\t\tb\n\t        }", result.as_code());

        // An `align_to_column` is no `align` tag: its column stays spaces, before an `indent` too
        let result = format_simple_with_options(
            &allocator,
            &indent(&format_args!(
                hard_line_break(),
                token("x;"),
                space(),
                align_to_column(&format_args!(token("{"), block_indent(&token("b")), token("}")))
            )),
            options.clone(),
        );
        assert_eq!("\tx; {\n\t   \tb\n\t   }", result.as_code());

        // An `align` inside it becomes a tab after the column; a blank line trims the column
        let result = format_simple_with_options(
            &allocator,
            &indent(&format_args!(
                hard_line_break(),
                token("x"),
                align_to_column(&format_args!(token("y"), empty_line(), align(2, &inner)))
            )),
            options,
        );
        assert_eq!("\txy\n\n\t a\n\t \t\tb", result.as_code());
    }

    #[test]
    fn prefix_align_prints_the_prefix_on_every_new_line() {
        let allocator = Allocator::default();
        let formatted = format_simple(
            &allocator,
            &format_args!(
                token(" * "),
                prefix_align(&" * ", &format_args!(token("a"), hard_line_break(), token("b"))),
                hard_line_break(),
                token("c")
            ),
        );
        // No prefix leaks onto the line after the tag
        assert_eq!(" * a\n * b\nc", formatted.as_code());

        // A break ending the scope opens a prefixed line (a line's indention is its break's, see `indent`)
        let formatted = format_simple(
            &allocator,
            &format_args!(
                token(" * "),
                prefix_align(&" * ", &format_args!(token("a"), hard_line_break())),
                token("b")
            ),
        );
        assert_eq!(" * a\n * b", formatted.as_code());
    }

    #[test]
    fn prefix_align_keeps_its_order_with_align_and_indent() {
        let allocator = Allocator::default();
        let inner = test_format_with(|f| write!(f, [token("a"), hard_line_break(), token("b")]));
        let formatted = format_simple(
            &allocator,
            &format_args!(
                align(2, &prefix_align(&"> ", &inner)),
                hard_line_break(),
                prefix_align(&"> ", &align(2, &inner)),
                hard_line_break(),
                prefix_align(&"> ", &indent(&prefix_align(&"> ", &inner)))
            ),
        );
        assert_eq!("a\n  > b\na\n>   b\na\n>   > b", formatted.as_code());
    }

    #[test]
    fn prefix_align_nests_and_survives_suffix_mechanics() {
        let allocator = Allocator::default();
        let body = test_format_with(|f| {
            write!(
                f,
                [
                    token("a"),
                    line_suffix(&token(" // c")),
                    hard_line_break(),
                    token("b"),
                    hard_line_break(),
                    token("e")
                ]
            );
        });
        let formatted = format_simple(
            &allocator,
            &format_args!(
                token("> > "),
                prefix_align(&"> ", &prefix_align(&"> ", &body)),
                hard_line_break(),
                token("f")
            ),
        );
        assert_eq!("> > a // c\n> > b\n> > e\nf", formatted.as_code());
    }

    #[test]
    fn prefix_align_blank_lines_keep_a_trimmed_prefix() {
        let allocator = Allocator::default();
        let formatted = format_simple(
            &allocator,
            &format_args!(
                token("/**"),
                prefix_align(
                    &" * ",
                    &format_args!(
                        hard_line_break(),
                        token("a"),
                        empty_line(),
                        token("b"),
                        exact_line_breaks(3),
                        align(2, &format_args!(token("c"), empty_line(), token("d")))
                    )
                ),
                hard_line_break(),
                token(" */")
            ),
        );
        // Levels and aligns after the last prefix are trailing whitespace, trimmed like Prettier does
        assert_eq!("/**\n * a\n *\n * b\n *\n *\n * c\n *\n *   d\n */", formatted.as_code());
    }

    #[test]
    fn prefix_align_narrows_the_line_for_groups() {
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            write!(
                f,
                [
                    group(&format_args!(
                        token("aaaa"),
                        soft_line_break_or_space(),
                        token("bbbb"),
                        soft_line_break_or_space(),
                        token("cccc")
                    )),
                    hard_line_break(),
                    token("x")
                ]
            );
        });
        let options = PrinterOptions {
            print_width: PrintWidth::new(16),
            indent_style: IndentStyle::Space,
            indent_width: 2.try_into().unwrap(),
            line_ending: LineEnding::Lf,
        };
        // 14 columns fit alone, not behind a 4-column prefix
        let plain = format_simple_with_options(&allocator, &content, options.clone());
        assert_eq!("aaaa bbbb cccc\nx", plain.as_code());
        let prefixed = format_simple_with_options(
            &allocator,
            &format_args!(token("> > "), prefix_align(&"> > ", &content)),
            options.clone(),
        );
        assert_eq!("> > aaaa\n> > bbbb\n> > cccc\n> > x", prefixed.as_code());

        // A group that measures past its first line counts the prefix on every line
        let lines = test_format_with(|f| {
            write!(
                f,
                [group(&format_args!(
                    if_group_fits_on_line(&format_args!(
                        token("aaaa"),
                        hard_line_break(),
                        token("bbbbbbbbbbbbbb")
                    )),
                    if_group_breaks(&token("broken"))
                ))
                .fits_all_lines(true)]
            );
        });
        let plain = format_simple_with_options(&allocator, &lines, options.clone());
        assert_eq!("aaaa\nbbbbbbbbbbbbbb", plain.as_code());
        let prefixed = format_simple_with_options(
            &allocator,
            &format_args!(token(" * "), prefix_align(&" * ", &lines)),
            options.clone(),
        );
        assert_eq!(" * broken", prefixed.as_code());

        // Also a prefix the measured group opens itself
        let inside = test_format_with(|f| {
            write!(
                f,
                [
                    token(" * "),
                    group(&format_args!(
                        prefix_align(
                            &" * ",
                            &if_group_fits_on_line(&format_args!(
                                token("aaaa"),
                                hard_line_break(),
                                token("bbbbbbbbbbbbbb")
                            ))
                        ),
                        if_group_breaks(&token("broken"))
                    ))
                    .fits_all_lines(true)
                ]
            );
        });
        let prefixed = format_simple_with_options(&allocator, &inside, options);
        assert_eq!(" * broken", prefixed.as_code());
    }

    #[test]
    fn prefix_align_in_tab_mode_flushes_the_align_before_it_only() {
        let allocator = Allocator::default();
        let inner = test_format_with(|f| write!(f, [token("a"), hard_line_break(), token("b")]));
        let formatted = format_simple_with_options(
            &allocator,
            &format_args!(
                align(2, &prefix_align(&"> ", &align(2, &inner))),
                hard_line_break(),
                indent(&inner),
                hard_line_break(),
                token("x"),
                align_to_column(&prefix_align(&"> ", &inner))
            ),
            PrinterOptions {
                indent_style: IndentStyle::Tab,
                line_ending: LineEnding::Lf,
                ..PrinterOptions::default()
            },
        );
        // Prettier's `makeAlign`: aligns before a string align become tabs, the trailing one stays spaces;
        // a column stays spaces before a prefix
        assert_eq!("a\n\t>   b\na\n\tb\nxa\n > b", formatted.as_code());
    }

    #[test]
    fn align_to_column_starts_later_lines_where_its_content_starts() {
        let allocator = Allocator::default();
        let comment = test_format_with(|f| {
            write!(
                f,
                [
                    token("x;"),
                    space(),
                    align_to_column(&format_args!(
                        token("/* a"),
                        hard_line_break(),
                        token(" * b */")
                    ))
                ]
            );
        });

        let result = format_simple(&allocator, &indent(&comment));
        assert_eq!("x; /* a\n    * b */", result.as_code());

        let options = PrinterOptions {
            indent_style: IndentStyle::Tab,
            indent_width: 2.try_into().unwrap(),
            ..PrinterOptions::default()
        };
        let result = format_simple_with_options(
            &allocator,
            &indent(&format_args!(hard_line_break(), indent(&comment))),
            options,
        );
        assert_eq!("\tx; /* a\n\t    * b */", result.as_code());
    }

    #[test]
    fn align_to_column_reaches_a_wide_column_after_multiline_text() {
        let allocator = Allocator::default();
        let padding = " ".repeat(260);
        let multiline = format!("first line\n{padding}");
        let result = format_simple(
            &allocator,
            &format_args!(
                text(&multiline),
                align_to_column(&format_args!(token("/* a"), hard_line_break(), token(" * b */")))
            ),
        );
        assert_eq!(format!("{multiline}/* a\n{padding} * b */"), result.as_code());
    }

    #[test]
    fn indent_from_line_indents_past_the_line_its_content_starts_on() {
        let allocator = Allocator::default();
        let block = test_format_with(|f| {
            write!(
                f,
                [indent_from_line(&format_args!(token("[a"), hard_line_break(), token("b]")))]
            );
        });

        let result = format_simple(
            &allocator,
            &indent(&format_args!(hard_line_break(), token("x ="), space(), block)),
        );
        assert_eq!("  x = [a\n    b]", result.as_code());

        let result = format_simple(
            &allocator,
            &indent(&format_args!(
                hard_line_break(),
                token("x ="),
                indent(&format_args!(hard_line_break(), block))
            )),
        );
        assert_eq!("  x =\n    [a\n    b]", result.as_code());

        let options = PrinterOptions {
            indent_style: IndentStyle::Tab,
            indent_width: 2.try_into().unwrap(),
            ..PrinterOptions::default()
        };
        let result = format_simple_with_options(
            &allocator,
            &indent(&format_args!(hard_line_break(), token("x ="), space(), block)),
            options,
        );
        assert_eq!("\tx = [a\n\t\tb]", result.as_code());
    }

    #[test]
    fn line_indent_writes_the_indention_of_a_new_line_in_place() {
        let allocator = Allocator::default();
        let block = test_format_with(|f| {
            write!(
                f,
                [indent_from_line(&format_args!(
                    token("[a;"),
                    line_indent(),
                    token("b"),
                    hard_line_break(),
                    token("c]")
                ))]
            );
        });

        let result = format_simple(
            &allocator,
            &indent(&format_args!(hard_line_break(), token("x ="), space(), block)),
        );
        assert_eq!("  x = [a;    b\n    c]", result.as_code());

        let options =
            PrinterOptions { indent_style: IndentStyle::Tab, ..PrinterOptions::default() };
        let result = format_simple_with_options(
            &allocator,
            &indent(&format_args!(hard_line_break(), token("x ="), space(), block)),
            options,
        );
        assert_eq!("\tx = [a;\t\tb\n\t\tc]", result.as_code());
    }

    #[test]
    fn line_indent_counts_toward_the_width_of_its_line() {
        let allocator = Allocator::default();
        let options =
            PrinterOptions { print_width: PrintWidth::new(10), ..PrinterOptions::default() };
        let result = format_simple_with_options(
            &allocator,
            &indent(&format_args!(
                hard_line_break(),
                group(&format_args!(
                    token("aaaa"),
                    soft_line_break_or_space(),
                    token("b"),
                    line_indent(),
                    token("c")
                ))
            )),
            options,
        );
        assert_eq!("  aaaa\n  b  c", result.as_code());
    }

    #[test]
    fn it_prints_consecutive_hard_lines_as_one() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(
                token("a"),
                hard_line_break(),
                hard_line_break(),
                hard_line_break(),
                token("b"),
            ),
        );

        assert_eq!("a\nb", result.as_code());
    }

    #[test]
    fn exact_line_breaks_are_never_collapsed() {
        let allocator = Allocator::default();
        // Mid-line: the first break ends the line, the rest are blank lines
        let formatted =
            format_simple(&allocator, &format_args!(token("a"), exact_line_breaks(3), token("b")));
        assert_eq!("a\n\n\nb", formatted.as_code());
    }

    #[test]
    fn exact_line_breaks_print_from_the_start_of_a_line() {
        let allocator = Allocator::default();
        // From the start of a line every break becomes a blank line
        // (a hard_line_break would print nothing in this state).
        let formatted = format_simple(
            &allocator,
            &format_args!(token("a"), hard_line_break(), exact_line_breaks(1), token("b")),
        );
        assert_eq!("a\n\nb", formatted.as_code());
    }

    #[test]
    fn exact_line_breaks_print_after_an_empty_line() {
        let allocator = Allocator::default();
        // A preceding blank line does not reduce the count.
        let formatted = format_simple(
            &allocator,
            &format_args!(token("a"), empty_line(), exact_line_breaks(2), token("b")),
        );
        assert_eq!("a\n\n\n\nb", formatted.as_code());
    }

    #[test]
    fn consecutive_exact_line_breaks_accumulate() {
        let allocator = Allocator::default();
        let formatted = format_simple(
            &allocator,
            &format_args!(token("a"), exact_line_breaks(2), exact_line_breaks(2), token("b")),
        );
        // 2 breaks (line ending + 1 blank), then 2 more blanks.
        assert_eq!("a\n\n\n\nb", formatted.as_code());
    }

    #[test]
    fn exact_line_breaks_clear_the_pending_space() {
        let allocator = Allocator::default();
        let formatted = format_simple(
            &allocator,
            &format_args!(token("a"), space(), exact_line_breaks(1), token("b")),
        );
        assert_eq!("a\nb", formatted.as_code());
    }

    #[test]
    fn empty_line_after_mid_line_single_exact_break_adds_a_blank() {
        let allocator = Allocator::default();
        // Mid-line count=1 leaves no blank behind: the empty_line may still add one.
        let formatted = format_simple(
            &allocator,
            &format_args!(token("a"), exact_line_breaks(1), empty_line(), token("b")),
        );
        assert_eq!("a\n\nb", formatted.as_code());
    }

    #[test]
    fn empty_line_after_blank_leaving_exact_breaks_is_capped() {
        let allocator = Allocator::default();
        // Mid-line count=2 leaves a blank: the empty_line is capped.
        let formatted = format_simple(
            &allocator,
            &format_args!(token("a"), exact_line_breaks(2), empty_line(), token("b")),
        );
        assert_eq!("a\n\nb", formatted.as_code());

        // From the start of a line even count=1 leaves a blank
        // (no break is consumed as a line ending), so the empty_line is capped too.
        let formatted = format_simple(
            &allocator,
            &format_args!(
                token("a"),
                hard_line_break(),
                exact_line_breaks(1),
                empty_line(),
                token("b")
            ),
        );
        assert_eq!("a\n\nb", formatted.as_code());
    }

    #[test]
    fn exact_line_breaks_flush_pending_line_suffixes() {
        let allocator = Allocator::default();
        // A pending line suffix flushes onto the current line, not past the breaks.
        let formatted = format_simple(
            &allocator,
            &format_args!(
                token("a"),
                line_suffix(&format_args!(space(), token("// c"))),
                exact_line_breaks(2),
                token("b")
            ),
        );
        assert_eq!("a // c\n\nb", formatted.as_code());
    }

    #[test]
    fn hard_line_break_after_exact_line_breaks_is_absorbed() {
        let allocator = Allocator::default();
        let formatted = format_simple(
            &allocator,
            &format_args!(token("a"), exact_line_breaks(2), hard_line_break(), token("b")),
        );
        assert_eq!("a\n\nb", formatted.as_code());
    }

    #[test]
    fn exact_line_breaks_blank_lines_carry_no_indention() {
        let allocator = Allocator::default();
        let formatted = format_simple(
            &allocator,
            &format_args!(
                token("a"),
                block_indent(&format_args!(token("b"), exact_line_breaks(2), token("c"))),
                token("d")
            ),
        );
        assert_eq!("a\n  b\n\n  c\nd", formatted.as_code());
    }

    #[test]
    fn it_prints_consecutive_empty_lines_as_one() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(token("a"), empty_line(), empty_line(), empty_line(), token("b"),),
        );

        assert_eq!("a\n\nb", result.as_code());
    }

    #[test]
    fn it_prints_consecutive_mixed_lines_as_one() {
        let allocator = Allocator::default();
        let result = format_simple(
            &allocator,
            &format_args!(
                token("a"),
                empty_line(),
                hard_line_break(),
                empty_line(),
                hard_line_break(),
                token("b"),
            ),
        );

        assert_eq!("a\n\nb", result.as_code());
    }

    #[test]
    fn fill_of_single_token_entries_breaks_at_the_print_width() {
        // Every item and separator is a single-element entry, measured without the walk:
        // `aaaa bbbbb` fills the width exactly, `cc dddddddd` is one over it with the separator's space
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            f.fill()
                .entry(&soft_line_break_or_space(), &token("aaaa"))
                .entry(&soft_line_break_or_space(), &token("bbbbb"))
                .entry(&soft_line_break_or_space(), &token("cc"))
                .entry(&soft_line_break_or_space(), &token("dddddddd"))
                .finish();
        });
        let result = format_simple_with_options(
            &allocator,
            &content,
            PrinterOptions::default().with_print_width(PrintWidth::new(10)),
        );

        assert_eq!("aaaa bbbbb\ncc\ndddddddd", result.as_code());
    }

    #[test]
    fn fill_separator_decided_flat_is_measured_flat_by_a_group_in_the_item() {
        // The group after the item's hard line is measured again, and the walk goes on into the
        // separator the fill decided to print flat: its expanded-only `!!!!` does not count
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            f.fill()
                .entry(
                    &soft_line_break_or_space(),
                    &format_args!(
                        token("a"),
                        hard_line_break(),
                        group(&format_args!(token("b"), soft_line_break(), token("c")))
                    ),
                )
                .entry(
                    &format_args!(if_group_breaks(&token("!!!!")), soft_line_break_or_space()),
                    &token("d"),
                )
                .finish();
        });
        let result = format_simple_with_options(
            &allocator,
            &content,
            PrinterOptions::default().with_print_width(PrintWidth::new(4)),
        );

        assert_eq!("a\nbc d", result.as_code());
    }

    #[test]
    fn test_fill_breaks() {
        let allocator = Allocator::default();
        let context = SimpleFormatContext::default();
        let mut state = FormatState::new(context, &allocator);
        let mut formatter = Formatter::new(&mut state);

        formatter
            .fill()
            // These all fit on the same line together
            .entry(&soft_line_break_or_space(), &format_args!(token("1"), token(",")))
            .entry(&soft_line_break_or_space(), &format_args!(token("2"), token(",")))
            .entry(&soft_line_break_or_space(), &format_args!(token("3"), token(",")))
            // This one fits on a line by itself,
            .entry(&soft_line_break_or_space(), &format_args!(token("723493294"), token(",")))
            // fits without breaking
            .entry(
                &soft_line_break_or_space(),
                &group(&format_args!(token("["), soft_block_indent(&token("5")), token("],"))),
            )
            // this one must be printed in expanded mode to fit
            .entry(
                &soft_line_break_or_space(),
                &group(&format_args!(
                    token("["),
                    soft_block_indent(&token("123456789")),
                    token("]"),
                )),
            )
            .finish();

        let document = Document::new(formatter.into_vec());

        let printed = print_both_ways(
            &document,
            PrinterOptions::default()
                .with_indent_style(IndentStyle::Tab)
                .with_print_width(PrintWidth::new(10)),
        );

        assert_eq!(printed.as_code(), "1, 2, 3,\n723493294,\n[5],\n[\n\t123456789\n]");
    }

    #[test]
    fn fill_measures_entries_after_line_breaks() {
        for (line_break, expected) in [
            (hard_line_break(), "    aaaa,\n    // x\n    bbbb,\n    cccc, d"),
            (empty_line(), "    aaaa,\n    // x\n\n    bbbb,\n    cccc, d"),
            (literal_line_break(), "    aaaa,\n    // x\n    bbbb,\n    cccc, d"),
        ] {
            let allocator = Allocator::default();
            let printed = format_simple_with_options(
                &allocator,
                &group(&indent(&format_args!(
                    soft_line_break(),
                    test_format_with(|f| {
                        f.fill()
                            .entry(&soft_line_break_or_space(), &token("aaaa,"))
                            .entry(
                                &soft_line_break_or_space(),
                                &format_args!(
                                    token("// x"),
                                    mark_as_root(&line_break),
                                    token("bbbb,")
                                ),
                            )
                            .entry(&soft_line_break_or_space(), &token("cccc,"))
                            .entry(&soft_line_break_or_space(), &token("d"))
                            .finish();
                    })
                ))),
                PrinterOptions {
                    print_width: PrintWidth::new(12),
                    indent_width: 4.try_into().unwrap(),
                    ..PrinterOptions::default()
                },
            );

            assert_eq!(printed.as_code(), expected);
        }
    }

    #[test]
    fn fill_literal_line_measures_from_the_root_indent() {
        for (marked_root, expected) in [
            (true, "    aaaa, // x\n    bbbb,\n    cccc, d"),
            (false, "    aaaa, // x\nbbbb, cccc, d"),
        ] {
            let allocator = Allocator::default();
            let printed = format_simple_with_options(
                &allocator,
                &group(&indent(&format_args!(
                    soft_line_break(),
                    test_format_with(|f| {
                        f.fill()
                            .entry(&soft_line_break_or_space(), &token("aaaa,"))
                            .entry(
                                &soft_line_break_or_space(),
                                &format_args!(
                                    token("// x"),
                                    test_format_with(|f| {
                                        if marked_root {
                                            mark_as_root(&literal_line_break()).fmt(f);
                                        } else {
                                            literal_line_break().fmt(f);
                                        }
                                    }),
                                    space(),
                                    token("bbbb,")
                                ),
                            )
                            .entry(&soft_line_break_or_space(), &token("cccc,"))
                            .entry(&soft_line_break_or_space(), &token("d"))
                            .finish();
                    })
                ))),
                PrinterOptions {
                    print_width: PrintWidth::new(15),
                    indent_width: 4.try_into().unwrap(),
                    ..PrinterOptions::default()
                },
            );

            assert_eq!(printed.as_code(), expected);
        }
    }

    #[test]
    fn fill_last_item_measures_attached_syntax_after_its_group() {
        let allocator = Allocator::default();
        let printed = format_simple_with_options(
            &allocator,
            &format_args!(
                group(&format_args!(
                    token("Map<"),
                    indent(&format_args!(
                        soft_line_break(),
                        test_format_with(|f| {
                            f.fill()
                                .entry(
                                    &soft_line_break_or_space(),
                                    &format_args!(token("foo"), token(",")),
                                )
                                .entry(&soft_line_break_or_space(), &token("bar"))
                                .finish();
                        })
                    )),
                    token(">")
                )),
                space(),
                token("name")
            ),
            PrinterOptions {
                print_width: PrintWidth::new(11),
                indent_width: 2.try_into().unwrap(),
                ..PrinterOptions::default()
            },
        );

        assert_eq!(printed.as_code(), "Map<\n  foo,\n  bar> name");
    }

    #[test]
    fn line_suffix_after_fill_does_not_break_its_entries() {
        let allocator = Allocator::default();
        let printed = format_simple(
            &allocator,
            &format_args!(
                test_format_with(|f| {
                    f.fill()
                        .entry(&soft_line_break_or_space(), &token("a"))
                        .entry(&soft_line_break_or_space(), &token("b"))
                        .finish();
                }),
                token(";"),
                line_suffix(&token(" // c")),
                expand_parent(),
            ),
        );

        assert_eq!(printed.as_code(), "a b; // c");
    }

    #[test]
    fn line_suffix_printed_at_end() {
        let allocator = Allocator::default();
        let printed = format_simple(
            &allocator,
            &format_args!(
                group(&format_args!(
                    token("["),
                    soft_block_indent(&test_format_with(|f| {
                        f.fill()
                            .entry(
                                &soft_line_break_or_space(),
                                &format_args!(token("1"), token(",")),
                            )
                            .entry(
                                &soft_line_break_or_space(),
                                &format_args!(token("2"), token(",")),
                            )
                            .entry(
                                &soft_line_break_or_space(),
                                &format_args!(token("3"), if_group_breaks(&token(","))),
                            )
                            .finish();
                    })),
                    token("]")
                )),
                token(";"),
                &line_suffix(&format_args!(space(), token("// trailing"), space()))
            ),
        );

        assert_eq!(printed.as_code(), "[1, 2, 3]; // trailing");
    }

    #[test]
    fn line_suffix_group_measures_to_the_end_of_its_line() {
        let allocator = Allocator::default();
        let options =
            || PrinterOptions { print_width: PrintWidth::new(10), ..PrinterOptions::default() };
        let suffix = |content: &'static str| {
            test_format_with(move |f| {
                write!(
                    f,
                    [line_suffix(&format_args!(
                        hard_line_break(),
                        group(&format_args!(
                            token("["),
                            soft_block_indent(&token(content)),
                            token("]")
                        ))
                    ))]
                );
            })
        };

        let flushed_at_break = format_simple_with_options(
            &allocator,
            &format_args!(token("a"), suffix("b"), token(";"), hard_line_break()),
            options(),
        );
        assert_eq!(flushed_at_break.as_code(), "a;\n[b]\n");

        let flushed_at_end = format_simple_with_options(
            &allocator,
            &format_args!(token("a"), suffix("b"), token(";")),
            options(),
        );
        assert_eq!(flushed_at_end.as_code(), "a;\n[b]");

        let expanded_by_next_suffix = format_simple_with_options(
            &allocator,
            &format_args!(
                token("a"),
                suffix("b"),
                line_suffix(&token("cccccccc")),
                hard_line_break()
            ),
            options(),
        );
        assert_eq!(expanded_by_next_suffix.as_code(), "a\n[\n  b\n]cccccccc\n");
    }

    #[test]
    fn conditional_with_group_id_in_fits() {
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            let group_id = f.state().group_id("test");
            write!(
                f,
                [
                    group(&format_args!(
                        token("The referenced group breaks."),
                        hard_line_break()
                    ))
                    .with_group_id(Some(group_id)),
                    group(&format_args!(
                        token("This group breaks because:"),
                        soft_line_break_or_space(),
                        if_group_fits_on_line(&token("This content fits but should not be printed.")).with_group_id(Some(group_id)),
                        if_group_breaks(&token("It measures with the 'if_group_breaks' variant because the referenced group breaks and that's just way too much text.")).with_group_id(Some(group_id)),
                    ))
                ]
            );
        });

        let printed = format_simple(&allocator, &content);

        assert_eq!(
            printed.as_code(),
            "The referenced group breaks.\nThis group breaks because:\nIt measures with the 'if_group_breaks' variant because the referenced group breaks and that's just way too much text."
        );
    }

    /// A conditional content that precedes its group only prints because the measurement of
    /// the enclosing group walked into that group and noted its mode.
    /// Skipping a group by its flat summary must leave the same notes.
    #[test]
    fn forward_group_reference_reads_the_mode_noted_by_a_measurement() {
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            let id = f.state().group_id("later");
            write!(
                f,
                [group(&format_args!(
                    if_group_breaks(&token("breaks ")).with_group_id(Some(id)),
                    if_group_fits_on_line(&token("fits ")).with_group_id(Some(id)),
                    // Skipped as a whole: the group with the id is nested in it
                    group(&format_args!(
                        token("a"),
                        group(&token("b")).with_group_id(Some(id)),
                        token("c")
                    )),
                    soft_line_break_or_space(),
                    token(
                        "this text does not fit on the rest of the line, so the outer group breaks, .........."
                    )
                ))]
            );
        });
        let options =
            PrinterOptions { print_width: PrintWidth::new(80), ..PrinterOptions::default() };
        let printed = format_simple_with_options(&allocator, &content, options);

        assert_eq!(
            printed.as_code(),
            "fits abc\nthis text does not fit on the rest of the line, so the outer group breaks, .........."
        );
    }

    /// A conditional content left out when flat that ends in an interned slice:
    /// the group around it has no flat summary, whose skip of that content scans one slice
    /// (it would miss the group `g` after it, and the condition on `g` after the group).
    /// The same nested in a conditional content left out when flat, which drops what it holds.
    #[test]
    fn conditional_content_ending_in_interned_content_has_no_flat_summary() {
        let print = |nested: bool| {
            let allocator = Allocator::default();
            let content = test_format_with(|f| {
                let id = f.state().group_id("g");
                let expanded = || {
                    FormatElement::Tag(Tag::StartConditionalContent(Condition::new(
                        PrintMode::Expanded,
                    )))
                };
                let end = || FormatElement::Tag(Tag::EndConditionalContent);
                let tail = Interned::new(ArenaVec::from_iter_in(
                    [FormatElement::token("X"), end()],
                    &f.allocator(),
                ));
                f.write_element(FormatElement::Tag(Tag::StartGroup(Group::new())));
                f.write_element(FormatElement::token("a"));
                if nested {
                    f.write_element(expanded());
                }
                f.write_element(expanded());
                f.write_element(FormatElement::Interned(tail));
                if nested {
                    f.write_element(FormatElement::token("Y"));
                    f.write_element(end());
                }
                write!(f, [group(&token("b")).with_group_id(Some(id))]);
                f.write_element(FormatElement::Tag(Tag::EndGroup));
                write!(f, [if_group_fits_on_line(&token("12345678")).with_group_id(Some(id))]);
            });
            format_simple_with_options(&allocator, &content, narrow_options()).into_code()
        };

        assert_eq!(print(false), "aXb");
        assert_eq!(print(true), "aXYb");
    }

    /// A printed group cloned into rewritten IR leaves the printer's notes behind:
    /// they describe the content it was printed with.
    #[test]
    fn cloned_group_is_analyzed_again() {
        let allocator = Allocator::default();
        let mut state = FormatState::new(SimpleFormatContext::default(), &allocator);
        let mut buffer = Formatter::new(&mut state);
        write!(buffer, [group(&format_args!(token("a"), soft_line_break_or_space(), token("b")))]);
        let elements = buffer.into_vec();
        let printed = Printer::with_capacity(0, narrow_options()).print(&elements).unwrap();
        assert_eq!(printed.as_code(), "a b");

        let rewritten = ArenaVec::from_iter_in(
            elements.iter().enumerate().map(|(index, element)| {
                if index == 1 { FormatElement::token("12345678") } else { element.clone() }
            }),
            &&allocator,
        );
        let printed = Printer::with_capacity(0, narrow_options()).print(&rewritten).unwrap();

        assert_eq!(printed.as_code(), "12345678\nb");
    }

    /// `a b c d` in a group, with `b c` in a group written in `mode` that holds
    /// a hard line break between `b` and `c`, or that a hard line break follows.
    fn print_forced_break(mode: GroupMode, inside: bool) -> String {
        let allocator = Allocator::default();
        let root = test_format_with(|f| {
            let line = test_format_with(|f| {
                if inside {
                    write!(f, [hard_line_break()]);
                } else {
                    write!(f, [soft_line_break_or_space()]);
                }
            });
            let content = test_format_with(|f| write!(f, [token("b"), line, token("c")]));
            let inner = group(&content).with_mode(mode);
            let after = test_format_with(|f| {
                if inside {
                    write!(f, [soft_line_break_or_space()]);
                } else {
                    write!(f, [hard_line_break()]);
                }
            });
            write!(
                f,
                [group(&format_args!(
                    token("a"),
                    soft_line_break_or_space(),
                    inner,
                    after,
                    token("d")
                ))]
            );
        });
        format_simple(&allocator, &root).into_code()
    }

    #[test]
    fn a_forced_line_break_expands_the_groups_around_it_up_to_one_that_expands_alone() {
        for mode in [
            GroupMode::Flat,
            GroupMode::MeasureFlat,
            GroupMode::FirstFallback,
            GroupMode::LastResort,
            GroupMode::FlatLines,
        ] {
            assert_eq!(print_forced_break(mode, true), "a\nb\nc\nd", "{mode:?}");
            assert_eq!(print_forced_break(mode, false), "a\nb c\nd", "{mode:?}");
        }
        assert_eq!(print_forced_break(GroupMode::Expand, true), "a\nb\nc\nd");
        assert_eq!(print_forced_break(GroupMode::Expand, false), "a\nb\nc\nd");
        // The group around it stays flat, and so does the group after the line
        assert_eq!(print_forced_break(GroupMode::ExpandAlone, true), "a b\nc d");
        assert_eq!(print_forced_break(GroupMode::ExpandAlone, false), "a\nb\nc\nd");
    }

    /// A group that fits all lines and a normal group hold the same interned content, `a`, a hard line, `b`.
    /// The hard line expands the normal group, and not the one that fits all lines,
    /// whichever group the printer reaches first.
    #[test]
    fn a_hard_line_in_shared_content_expands_only_the_groups_it_breaks() {
        let print = |all_lines_first: bool| {
            let allocator = Allocator::default();
            let root = test_format_with(|f| {
                let shared = f
                    .intern(&format_args!(token("a"), hard_line_break(), token("b")))
                    .expect("not empty");
                let shared = test_format_with(|f| f.write_element(shared.clone()));
                let content = test_format_with(|f| {
                    write!(f, [token("x"), soft_line_break_or_space(), shared]);
                });
                let normal = group(&content);
                let all_lines = group(&content).fits_all_lines(true);
                if all_lines_first {
                    write!(f, [all_lines, hard_line_break(), normal]);
                } else {
                    write!(f, [normal, hard_line_break(), all_lines]);
                }
            });
            format_simple(&allocator, &root).into_code()
        };

        assert_eq!(print(false), "x\na\nb\nx a\nb");
        assert_eq!(print(true), "x a\nb\nx\na\nb");
    }

    /// The groups after a printed group, measured with it in an expanded group
    /// the printer has not analyzed, are analyzed by the measurement: a fallback group
    /// whose hard line expands it is measured to its first line break.
    #[test]
    fn a_measurement_analyzes_the_groups_it_reaches_ahead_of_the_printer() {
        let allocator = Allocator::default();
        let options =
            PrinterOptions { print_width: PrintWidth::new(10), ..PrinterOptions::default() };
        let root = test_format_with(|f| {
            let fallback = test_format_with(|f| {
                write!(
                    f,
                    [
                        token("bb"),
                        soft_line_break(),
                        token("cccccccccc"),
                        hard_line_break(),
                        token("d")
                    ]
                );
            });
            write!(
                f,
                [group(&format_args!(
                    group(&format_args!(token("x"), soft_line_break_or_space(), token("y"))),
                    group(&fallback).measure_flat()
                ))
                .should_expand(true)]
            );
        });
        let printed = format_simple_with_options(&allocator, &root, options);

        assert_eq!(printed.as_code(), "x ybb\ncccccccccc\nd");
    }

    /// `x = f(aaaa) && b;` with the content after the `=` in a fallback group, and
    /// `x = (pp) -> f(aaaa) && bbbbbbbbbb;` with the lambda in a first operand: a layout measurement
    /// walks into these groups, measured flat, to the content it measures in the layout's mode
    /// and to the nested group, rather than skip them by their flat summaries.
    #[test]
    fn a_layout_measurement_walks_the_flat_groups_around_its_content() {
        use crate::builders::indent_if_group_breaks;

        let print = |width| {
            let content = test_format_with(|f| {
                let id = f.state().group_id("operator_line");
                let line = test_format_with(|f| write!(f, [indent(&soft_line_break_or_space())]));
                let code = test_format_with(|f| {
                    write!(f, [indent_if_group_breaks(&operands("&& b"), id)]);
                });
                write!(
                    f,
                    [
                        token("x ="),
                        group(&line).with_group_id(Some(id)).tries_layouts(),
                        group(&code).measure_flat(),
                        token(";")
                    ]
                );
            });
            let content = test_format_with(|f| write!(f, [group(&content)]));
            let options =
                PrinterOptions { print_width: PrintWidth::new(width), ..PrinterOptions::default() };
            format_simple_with_options(&Allocator::default(), &content, options).into_code()
        };
        let print_nested = |width| {
            let lambda = test_format_with(|f| {
                let id = f.state().group_id("arrow_line");
                write!(f, [group(&parenthesized("(", "pp")).first_operand(), token(" ->")]);
                write_after_operator(f, id, &operands("&& bbbbbbbbbb"), false);
            });
            let lambda = test_format_with(|f| write!(f, [group(&lambda).first_operand()]));
            print_assignment(&Allocator::default(), width, &lambda, true)
        };

        assert_eq!(print(17), "x = f(aaaa) && b;");
        assert_eq!(print(16), "x =\n  f(aaaa) && b;");
        assert_eq!(print(14), "x = f(aaaa)\n&& b;");
        assert_eq!(print(10), "x =\n  f(aaaa)\n  && b;");
        assert_eq!(print(8), "x = f(\n  aaaa\n)\n&& b;");
        for width in [34, 32, 24, 19, 17, 11] {
            assert_eq!(print_nested(width), print_nested_layouts(width), "width {width}");
        }
    }

    /// A flat group with a summary prints in one loop (`Printer::print_flat`):
    /// the content left out when flat stays out, and the content printed when flat is printed.
    #[test]
    fn flat_group_prints_only_the_flat_conditional_content() {
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            write!(
                f,
                [group(&format_args!(
                    token("a"),
                    if_group_breaks(&token("X")),
                    if_group_fits_on_line(&token("Y")),
                    soft_line_break_or_space(),
                    token("b")
                ))]
            );
        });

        let printed = format_simple(&allocator, &content);

        assert_eq!(printed.as_code(), "aY b");
    }

    /// Writes `broken` where the group `id` breaks, and `flat` where it stays flat.
    fn write_for_each_mode<'a>(
        f: &mut Formatter<'_, 'a, TestContext<'a>>,
        id: GroupId,
        broken: &impl Format<'a, TestContext<'a>>,
        flat: &impl Format<'a, TestContext<'a>>,
    ) {
        write!(
            f,
            [
                if_group_breaks(broken).with_group_id(Some(id)),
                if_group_fits_on_line(flat).with_group_id(Some(id)),
            ]
        );
    }

    /// Content written for both modes of a group, nested 64 deep: analyzed, measured, or printed
    /// once for each of its references, it would be walked 2^64 times.
    #[test]
    fn content_shared_by_conditional_content_is_walked_once() {
        let print = |width| {
            let allocator = Allocator::default();
            let content = test_format_with(|f| {
                let id = f.state().group_id("line");
                let mut nested = f.intern(&format_args!(token("a"), soft_line_break()));
                for _ in 0..64 {
                    let element = nested.take().expect("content");
                    let shared = test_format_with(|f| f.write_element(element.clone()));
                    nested = f.intern(&test_format_with(|f| {
                        write_for_each_mode(f, id, &shared, &shared);
                    }));
                }
                let nested = nested.expect("content");
                let nested = test_format_with(|f| f.write_element(nested.clone()));
                write!(
                    f,
                    [
                        group(&soft_line_break_or_space()).with_group_id(Some(id)),
                        group(&format_args!(nested, token("b")))
                    ]
                );
            });
            let content = test_format_with(|f| write!(f, [token("x"), content]));
            let options =
                PrinterOptions { print_width: PrintWidth::new(width), ..PrinterOptions::default() };
            format_simple_with_options(&allocator, &content, options).into_code()
        };

        assert_eq!(print(4), "x ab");
        assert_eq!(print(2), "x\nab");
        assert_eq!(print(1), "x\na\nb");
    }

    /// Shared content holds a hard line that expands only the group around its first reference:
    /// one that expands alone, or that fits all lines. At its second reference, it expands the
    /// groups around it, also when the printer reaches both together.
    #[test]
    fn a_hard_line_in_shared_conditional_content_expands_the_groups_around_each_reference() {
        let print = |expand_alone: bool| {
            let allocator = Allocator::default();
            let root = test_format_with(|f| {
                let id = f.state().group_id("flat");
                let shared = f
                    .intern(&format_args!(token("a"), hard_line_break(), token("b")))
                    .expect("not empty");
                let shared = test_format_with(|f| f.write_element(shared.clone()));
                let in_group = test_format_with(|f| {
                    if expand_alone {
                        write!(f, [group(&shared).expand_alone()]);
                    } else {
                        write!(f, [group(&shared).fits_all_lines(true)]);
                    }
                });
                let content = test_format_with(|f| {
                    write!(f, [token("x"), soft_line_break_or_space()]);
                    write_for_each_mode(f, id, &in_group, &shared);
                });
                write!(f, [group(&token("")).with_group_id(Some(id)), group(&content)]);
            });
            format_simple(&allocator, &root).into_code()
        };

        assert_eq!(print(true), "x\na\nb");
        assert_eq!(print(false), "x\na\nb");
    }

    /// A flat group with a summary notes its nested groups with an id as flat,
    /// for the conditional content after it that refers to them.
    #[test]
    fn flat_group_notes_its_nested_group_ids() {
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            let id = f.state().group_id("nested");
            write!(
                f,
                [
                    group(&format_args!(token("a"), group(&token("b")).with_group_id(Some(id)))),
                    if_group_breaks(&token(" breaks")).with_group_id(Some(id)),
                    if_group_fits_on_line(&token(" fits")).with_group_id(Some(id)),
                ]
            );
        });

        let printed = format_simple(&allocator, &content);

        assert_eq!(printed.as_code(), "ab fits");
    }

    /// A measurement of the layouts of a group notes the groups in the content after it in that content's mode:
    /// a flat group with a summary printed after it notes its nested groups as flat again,
    /// as printing them one by one does.
    #[test]
    fn flat_group_after_a_layout_measurement_notes_its_nested_group_ids() {
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            let call = f.state().group_id("call");
            let id = f.state().group_id("nested");
            write!(
                f,
                [
                    group(&format_args!(
                        group(&format_args!(token("f("), soft_line_break(), token(")")))
                            .with_group_id(Some(call))
                            .tries_layouts()
                            .nests_layouts(true),
                        indent_if_group_breaks(
                            &group(&format_args!(
                                token("c"),
                                group(&token("d")).with_group_id(Some(id))
                            )),
                            call
                        ),
                    )),
                    if_group_breaks(&token(" breaks")).with_group_id(Some(id)),
                    if_group_fits_on_line(&token(" fits")).with_group_id(Some(id)),
                ]
            );
        });

        let printed = format_simple(&allocator, &content);

        assert_eq!(printed.as_code(), "f()cd fits");
    }

    /// A `dedent` with no indention to drop still restores the one an enclosing `dedent` dropped (`end_dedent`),
    /// so a group that holds one changes the indention of the lines after it: it has no flat summary
    /// and prints element by element, as before.
    #[test]
    fn flat_group_with_a_nested_dedent_keeps_its_effect_on_the_indention() {
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            write!(
                f,
                [indent(&format_args!(
                    token("a"),
                    hard_line_break(),
                    dedent(&format_args!(
                        group(&format_args!(token("b"), dedent(&dedent(&token("c"))))),
                        hard_line_break(),
                        token("d")
                    ))
                ))]
            );
        });

        let printed = format_simple(&allocator, &content);

        assert_eq!(printed.as_code(), "a\n  bc\n  d");
    }

    /// A group that nests layouts decides its layout again when printed in a flat group:
    /// the flat group around it prints element by element, which breaks it here,
    /// as its content measured broken does not fit.
    #[test]
    fn flat_group_around_a_group_that_nests_layouts_prints_element_by_element() {
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            let id = f.state().group_id("call");
            write!(
                f,
                [group(&format_args!(
                    token("p "),
                    group(&format_args!(token("f("), soft_line_break(), token(")")))
                        .with_group_id(Some(id))
                        .tries_layouts()
                        .nests_layouts(true),
                    indent_if_group_breaks(&if_group_breaks(&token("xxxxxxxx")), id),
                    token(" q")
                ))]
            );
        });
        let options =
            PrinterOptions { print_width: PrintWidth::new(10), ..PrinterOptions::default() };

        let printed = format_simple_with_options(&allocator, &content, options);

        assert_eq!(printed.as_code(), "p f(\n) q");
    }

    /// The same group with an id printed twice, the second time inside an `indent_if_group_breaks` on it:
    /// its end tag undoes what its start tag did, whatever mode its group gets in between,
    /// for an indent as for a column count.
    /// Expanded, then flat: the indent it pushed is popped, not left for the align's end to pop instead of its own,
    /// nor for the next line of a measurement that goes on past a line break.
    #[test]
    fn indent_if_group_breaks_pops_the_indent_it_pushed() {
        for aligned in [false, true] {
            for measured in [false, true] {
                let allocator = Allocator::default();
                let content = test_format_with(|f| {
                    let id = f.state().group_id("g");
                    let reused = f.intern(&group(&token("abc")).with_group_id(Some(id))).unwrap();
                    let reused = test_format_with(|f| f.write_element(reused.clone()));
                    let indented = if aligned {
                        align_if_group_breaks(2, &reused, id)
                    } else {
                        indent_if_group_breaks(&reused, id)
                    };
                    write!(f, [token("123456"), reused, hard_line_break()]);
                    if measured {
                        write!(
                            f,
                            [group(&format_args!(
                                token("w"),
                                soft_line_break_or_space(),
                                indented,
                                hard_line_break(),
                                token("zzzzzzz")
                            ))
                            .fits_all_lines(true)]
                        );
                    } else {
                        write!(f, [align(3, &indented), hard_line_break(), token("z")]);
                    }
                });

                let printed = format_simple_with_options(&allocator, &content, narrow_options());

                let expected =
                    if measured { "123456abc\nw abc\nzzzzzzz" } else { "123456abc\nabc\nz" };
                assert_eq!(printed.as_code(), expected, "aligned: {aligned}, measured: {measured}");
            }
        }
    }

    /// Flat, then expanded: it pops nothing, as it pushed nothing (the enclosing indent stays).
    #[test]
    fn indent_if_group_breaks_pops_nothing_when_it_pushed_nothing() {
        for aligned in [false, true] {
            let allocator = Allocator::default();
            let content = test_format_with(|f| {
                let id = f.state().group_id("g");
                let reused = f.intern(&group(&token("123456")).with_group_id(Some(id))).unwrap();
                let reused = test_format_with(|f| f.write_element(reused.clone()));
                let content = test_format_with(|f| write!(f, [token("abc"), reused]));
                let indented = if aligned {
                    align_if_group_breaks(2, &content, id)
                } else {
                    indent_if_group_breaks(&content, id)
                };
                write!(
                    f,
                    [indent(&format_args!(
                        token("x"),
                        hard_line_break(),
                        reused,
                        hard_line_break(),
                        indented,
                        hard_line_break(),
                        token("z")
                    ))]
                );
            });

            let printed = format_simple_with_options(&allocator, &content, narrow_options());

            assert_eq!(printed.as_code(), "x\n  123456\n  abc123456\n  z", "aligned: {aligned}");
        }
    }

    /// Unbalanced tags in a group with a flat summary: the normal path returns an error,
    /// and a debug build stops `print_flat`, which would print them.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "in a group with a flat summary")]
    fn flat_group_with_unbalanced_tags_panics_in_debug_builds() {
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            f.write_element(FormatElement::Tag(Tag::StartGroup(Group::new())));
            f.write_element(FormatElement::Tag(Tag::StartIndent));
            f.write_element(FormatElement::token("x"));
            f.write_element(FormatElement::Tag(Tag::EndAlign));
            f.write_element(FormatElement::Tag(Tag::EndGroup));
        });

        format_simple(&allocator, &content);
    }

    /// Each tag kind in a group, in a place where an effect that outlives the group shows
    /// (an indent and a level dedent around it, a hard line after it):
    /// a group holding a tag that `Tag::flat` lets into a summary gets one, and prints as it does without,
    /// and a group holding one it keeps out gets none.
    #[test]
    fn every_tag_prints_with_a_flat_summary_as_without_or_keeps_the_group_from_one() {
        struct TestLabel;
        impl crate::format_element::tag::Label for TestLabel {
            fn id(&self) -> u32 {
                1
            }
            fn debug_name(&self) -> &'static str {
                "test"
            }
        }
        static PREFIX: &str = " * ";

        let allocator = Allocator::default();
        let state = FormatState::new(SimpleFormatContext::default(), &allocator);
        let id = state.group_id("g");
        let expanded = || Condition::new(PrintMode::Expanded);
        // A start tag, the content it needs, and its end tag, for every tag kind
        let samples = |kind: TagKind| -> Vec<(Tag, Vec<FormatElement<'static>>, Tag)> {
            let entry = || FormatElement::Tag(Tag::StartEntry);
            let end_entry = || FormatElement::Tag(Tag::EndEntry);
            match kind {
                TagKind::Indent => vec![(Tag::StartIndent, vec![], Tag::EndIndent)],
                TagKind::Align => {
                    vec![(
                        Tag::StartAlign(Align::new(2.try_into().unwrap())),
                        vec![],
                        Tag::EndAlign,
                    )]
                }
                TagKind::AlignToColumn => {
                    vec![(Tag::StartAlignToColumn, vec![], Tag::EndAlignToColumn)]
                }
                TagKind::IndentFromLine => {
                    vec![(Tag::StartIndentFromLine(1), vec![], Tag::EndIndentFromLine)]
                }
                TagKind::Prefix => {
                    vec![(Tag::StartPrefix(Prefix::new(&PREFIX)), vec![], Tag::EndPrefix)]
                }
                // A level dedent nested in another drops nothing, and restores what the outer one dropped
                TagKind::Dedent => vec![
                    (
                        Tag::StartDedent(DedentMode::Level),
                        vec![
                            FormatElement::Tag(Tag::StartDedent(DedentMode::Level)),
                            FormatElement::token("x"),
                            FormatElement::Tag(Tag::EndDedent(DedentMode::Level)),
                        ],
                        Tag::EndDedent(DedentMode::Level),
                    ),
                    (Tag::StartDedent(DedentMode::Root), vec![], Tag::EndDedent(DedentMode::Root)),
                ],
                TagKind::Group => vec![(Tag::StartGroup(Group::new()), vec![], Tag::EndGroup)],
                TagKind::ConditionalContent => vec![
                    (
                        Tag::StartConditionalContent(Condition::new(PrintMode::Flat)),
                        vec![FormatElement::token("x")],
                        Tag::EndConditionalContent,
                    ),
                    (
                        Tag::StartConditionalContent(expanded()),
                        vec![FormatElement::token("x")],
                        Tag::EndConditionalContent,
                    ),
                    (
                        Tag::StartConditionalContent(expanded().with_group_id(Some(id))),
                        vec![FormatElement::token("x")],
                        Tag::EndConditionalContent,
                    ),
                ],
                TagKind::IndentIfGroupBreaks => vec![
                    (
                        Tag::StartIndentIfGroupBreaks(id, None),
                        vec![],
                        Tag::EndIndentIfGroupBreaks(id),
                    ),
                    (
                        Tag::StartIndentIfGroupBreaks(id, Some(2.try_into().unwrap())),
                        vec![],
                        Tag::EndIndentIfGroupBreaks(id),
                    ),
                ],
                TagKind::Fill => vec![(
                    Tag::StartFill,
                    vec![entry(), FormatElement::token("x"), end_entry()],
                    Tag::EndFill,
                )],
                TagKind::Entry => vec![(Tag::StartEntry, vec![], Tag::EndEntry)],
                TagKind::LineSuffix => {
                    vec![(
                        Tag::StartLineSuffix,
                        vec![FormatElement::token("//")],
                        Tag::EndLineSuffix,
                    )]
                }
                TagKind::Labelled => {
                    vec![(Tag::StartLabelled(LabelId::of(TestLabel)), vec![], Tag::EndLabelled)]
                }
                TagKind::OrdersLayouts => {
                    vec![(Tag::StartOrdersLayouts(id, 0), vec![], Tag::EndOrdersLayouts(id))]
                }
                TagKind::MarkAsRoot => vec![(Tag::StartMarkAsRoot, vec![], Tag::EndMarkAsRoot)],
            }
        };
        let kinds = [
            TagKind::Indent,
            TagKind::Align,
            TagKind::AlignToColumn,
            TagKind::IndentFromLine,
            TagKind::Prefix,
            TagKind::Dedent,
            TagKind::Group,
            TagKind::ConditionalContent,
            TagKind::IndentIfGroupBreaks,
            TagKind::Fill,
            TagKind::Entry,
            TagKind::LineSuffix,
            TagKind::Labelled,
            TagKind::OrdersLayouts,
            TagKind::MarkAsRoot,
        ];
        let tag = FormatElement::Tag;
        for (start, content, end) in kinds.into_iter().flat_map(samples) {
            let summarized = |tag: &Tag| {
                !matches!(
                    tag.flat(),
                    FlatTag::StartOpaque | FlatTag::EndLineSuffix | FlatTag::Unsupported
                )
            };
            let expect_summary = summarized(&start) && summarized(&end);
            let label = format!("{start:?} .. {end:?}");

            let mut elements = vec![
                tag(Tag::StartGroup(Group::new().with_id(Some(id)))),
                FormatElement::token("g"),
                tag(Tag::EndGroup),
                FormatElement::Line(LineMode::Hard),
                tag(Tag::StartIndent),
                FormatElement::token("w"),
                FormatElement::Line(LineMode::Hard),
                tag(Tag::StartDedent(DedentMode::Level)),
            ];
            let index = elements.len();
            elements.extend([
                tag(Tag::StartGroup(Group::new())),
                FormatElement::token("a"),
                tag(start),
                FormatElement::token("b"),
                FormatElement::Line(LineMode::SoftOrSpace),
            ]);
            elements.extend(content);
            elements.extend([
                FormatElement::token("c"),
                tag(end),
                FormatElement::token("d"),
                tag(Tag::EndGroup),
                FormatElement::Line(LineMode::Hard),
                FormatElement::token("z"),
                tag(Tag::EndDedent(DedentMode::Level)),
                tag(Tag::EndIndent),
            ]);
            let elements = ArenaVec::from_iter_in(elements, &&allocator);

            let printed = Printer::with_capacity(0, narrow_options()).print(&elements);
            let walked =
                without_summaries(|| Printer::with_capacity(0, narrow_options()).print(&elements));
            assert_eq!(
                printed.unwrap().as_code(),
                walked.unwrap().as_code(),
                "{label}: printed differently by the flat summary"
            );
            let FormatElement::Tag(Tag::StartGroup(group)) = &elements[index] else {
                unreachable!()
            };
            assert_eq!(group.flat().is_some(), expect_summary, "{label}: the group's summary");
        }
    }

    #[test]
    fn out_of_order_group_ids() {
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            let id_1 = f.state().group_id("id-1");
            let id_2 = f.state().group_id("id-2");

            write!(
                f,
                [group(&token("Group with id-2")).with_group_id(Some(id_2)), hard_line_break()]
            );

            write!(f,
            [
                group(&token("Group with id-1 does not fit on the line because it exceeds the line width of 100 characters by..........")).with_group_id(Some(id_1)),
                hard_line_break()
            ]);

            write!(
                f,
                [
                    if_group_fits_on_line(&token("Group 2 fits")).with_group_id(Some(id_2)),
                    hard_line_break(),
                    if_group_breaks(&token("Group 1 breaks")).with_group_id(Some(id_1))
                ]
            );
        });

        let printed = format_simple(&allocator, &content);

        assert_eq!(
            printed.as_code(),
            r"Group with id-2
Group with id-1 does not fit on the line because it exceeds the line width of 100 characters by..........
Group 2 fits
Group 1 breaks"
        );
    }

    #[test]
    fn break_group_if_partial_string_exceeds_print_width() {
        let allocator = Allocator::default();
        let options =
            PrinterOptions { print_width: PrintWidth::new(10), ..PrinterOptions::default() };

        let result = format_simple_with_options(
            &allocator,
            &format_args!(group(&format_args!(
                token("("),
                soft_line_break(),
                text("This is a string\n containing a newline"),
                soft_line_break(),
                token(")")
            ))),
            options,
        );

        assert_eq!("(\nThis is a string\n containing a newline\n)", result.as_code());
    }

    #[test]
    fn a_flat_line_space_counts_only_when_text_follows() {
        // `(aaaaaaaa)` fills the width, and its trailing soft line prints no space before the hard line
        let allocator = Allocator::default();
        let result = format_simple_with_options(
            &allocator,
            &format_args!(
                group(&format_args!(
                    token("("),
                    soft_block_indent(&token("aaaaaaaa")),
                    token(")"),
                    soft_line_break_or_space()
                )),
                hard_line_break(),
                token("b")
            ),
            PrinterOptions::default().with_print_width(PrintWidth::new(10)),
        );

        assert_eq!("(aaaaaaaa)\nb", result.as_code());
    }

    /// Prints `content` in a `fits_all_lines` group, or `broken` when a line of it does not fit in
    /// 10 columns.
    fn print_fits_all_lines<'a>(
        allocator: &'a Allocator,
        content: &dyn Format<'a, TestContext<'a>>,
    ) -> String {
        let options =
            PrinterOptions { print_width: PrintWidth::new(10), ..PrinterOptions::default() };
        format_simple_with_options(
            allocator,
            &group(&format_args!(
                if_group_fits_on_line(&content),
                if_group_breaks(&token("broken"))
            ))
            .fits_all_lines(true),
            options,
        )
        .as_code()
        .to_string()
    }

    /// Whether or not its line break expands the groups around it.
    #[test]
    fn fits_all_lines_group_prints_flat_only_when_every_line_fits() {
        let allocator = Allocator::default();
        for line in [hard_line_break(), hard_line_break().without_expand_parent()] {
            let print = |last_line| {
                print_fits_all_lines(
                    &allocator,
                    &format_args!(token("short"), line, token(last_line)),
                )
            };

            assert_eq!(print("fits"), "short\nfits");
            assert_eq!(print("much too long"), "broken");
        }
    }

    #[test]
    fn fits_all_lines_group_counts_a_space_that_ends_a_line() {
        let allocator = Allocator::default();
        let print = |first| {
            print_fits_all_lines(
                &allocator,
                &format_args!(token(first), space(), hard_line_break(), token("b")),
            )
        };

        // A line the measurement goes on past still counts its pending `Space`
        assert_eq!(print("aaaaaaaaa"), "aaaaaaaaa\nb");
        assert_eq!(print("aaaaaaaaaa"), "broken");
    }

    #[test]
    fn fits_all_lines_group_aligns_after_a_flat_line_space() {
        let allocator = Allocator::default();
        let print = |last_line| {
            print_fits_all_lines(
                &allocator,
                &format_args!(
                    token("ab"),
                    soft_line_break_or_space(),
                    align_to_column(&format_args!(token("c"), hard_line_break(), token(last_line)))
                ),
            )
        };

        // The aligned line starts after the space the soft line prints
        assert_eq!(print("ddddddd"), "ab c\n   ddddddd");
        assert_eq!(print("dddddddd"), "broken");
    }

    #[test]
    fn last_resort_group_breaks_after_every_other_break() {
        let allocator = Allocator::default();
        let options =
            PrinterOptions { print_width: PrintWidth::new(10), ..PrinterOptions::default() };
        // A list in `mode` and a fallback break, the list first or second.
        let print = |list_first, mode| {
            let root = test_format_with(|f| {
                let separator = test_format_with(|f| {
                    write!(f, [group(&indent(&soft_line_break_or_space())).measure_flat()]);
                });
                let content = test_format_with(|f| {
                    write!(f, [token("<"), soft_block_indent(&token("bbbbbb")), token(">")]);
                });
                let list = match mode {
                    GroupMode::MeasureFlat => group(&content).measure_flat(),
                    GroupMode::LastResort => group(&content).last_resort(),
                    _ => group(&content),
                };
                if list_first {
                    write!(f, [list, separator, token("cc")]);
                } else {
                    write!(f, [token("aa"), separator, list]);
                }
            });
            format_simple_with_options(&allocator, &root, options.clone()).as_code().to_string()
        };

        // A fallback break counts a later fallback group's breaks, but not a last resort's.
        assert_eq!(print(false, GroupMode::MeasureFlat), "aa <\n  bbbbbb\n>");
        assert_eq!(print(false, GroupMode::LastResort), "aa\n  <bbbbbb>");
        // A last resort counts the fallback breaks after it, as a fallback group does.
        assert_eq!(print(true, GroupMode::Flat), "<\n  bbbbbb\n> cc");
        assert_eq!(print(true, GroupMode::LastResort), "<bbbbbb>\n  cc");
    }

    #[test]
    fn first_fallback_group_breaks_after_the_groups_before_it_and_before_later_fallbacks() {
        let allocator = Allocator::default();
        let options =
            PrinterOptions { print_width: PrintWidth::new(10), ..PrinterOptions::default() };
        // A group before a break in `mode`, and a fallback list after it.
        let print = |mode| {
            let root = test_format_with(|f| {
                let head = test_format_with(|f| {
                    write!(f, [token("aa"), soft_line_break_or_space()]);
                });
                let line = test_format_with(|f| write!(f, [indent(&soft_line_break_or_space())]));
                let content = test_format_with(|f| {
                    write!(f, [token("<"), soft_block_indent(&token("cccccc")), token(">")]);
                });
                write!(
                    f,
                    [
                        group(&head),
                        token("bb"),
                        group(&line).with_mode(mode),
                        group(&content).measure_flat()
                    ]
                );
            });
            format_simple_with_options(&allocator, &root, options.clone()).as_code().to_string()
        };

        // The group before measures an ordinary break broken, and a fallback flat.
        assert_eq!(print(GroupMode::Flat), "aa bb\n  <cccccc>");
        assert_eq!(print(GroupMode::MeasureFlat), "aa\nbb <\n  cccccc\n>");
        // It measures a first fallback flat too, which measures the list after it flat.
        assert_eq!(print(GroupMode::FirstFallback), "aa\nbb\n  <cccccc>");
    }

    #[test]
    fn a_group_that_expands_alone_leaves_the_groups_around_it_flat() {
        let allocator = Allocator::default();
        let options =
            PrinterOptions { print_width: PrintWidth::new(10), ..PrinterOptions::default() };
        // A group in `mode` inside a group that fits on the line.
        let print = |mode| {
            let root = test_format_with(|f| {
                let content = test_format_with(|f| {
                    write!(f, [token("b"), soft_line_break_or_space(), token("c")]);
                });
                let inner = match mode {
                    GroupMode::Expand => group(&content).should_expand(true),
                    GroupMode::ExpandAlone => group(&content).expand_alone(),
                    _ => group(&content),
                };
                write!(f, [group(&format_args!(token("a"), soft_line_break_or_space(), inner))]);
            });
            format_simple_with_options(&allocator, &root, options.clone()).as_code().to_string()
        };

        assert_eq!(print(GroupMode::Flat), "a b c");
        assert_eq!(print(GroupMode::Expand), "a\nb\nc");
        assert_eq!(print(GroupMode::ExpandAlone), "a b\nc");
    }

    #[test]
    fn hard_line_without_expand_parent_breaks_but_does_not_propagate() {
        // Prettier's `hardlineWithoutBreakParent`: always prints a line break,
        // yet the enclosing group still measures flat and its soft lines stay flat.
        let allocator = Allocator::default();
        let content = test_format_with(|f| {
            write!(
                f,
                [group(&format_args!(
                    token("a"),
                    soft_line_break_or_space(),
                    token("b"),
                    hard_line_break().without_expand_parent(),
                    token("c"),
                ))]
            );
        });

        let printed = format_simple(&allocator, &content);

        assert_eq!(printed.as_code(), "a b\nc");
    }

    /// A group that expands alone prints expanded in a flat group, which is measured to its first line break.
    #[test]
    fn a_group_around_one_that_expands_alone_is_measured_to_its_line_break() {
        let allocator = Allocator::default();
        let options =
            PrinterOptions { print_width: PrintWidth::new(10), ..PrinterOptions::default() };
        let root = test_format_with(|f| {
            let content = test_format_with(|f| {
                write!(f, [token("b"), soft_line_break_or_space(), token("cccccccccc")]);
            });
            write!(
                f,
                [group(&format_args!(
                    token("a"),
                    soft_line_break_or_space(),
                    group(&content).expand_alone()
                ))]
            );
        });
        let printed = format_simple_with_options(&allocator, &root, options);

        assert_eq!(printed.as_code(), "a b\ncccccccccc");
    }

    /// Prints `content` in an expanded `fits_last_line` group followed by `rest`,
    /// or `expanded` when that does not fit in 10 columns.
    fn print_fits_last_line<'a>(
        allocator: &'a Allocator,
        content: &dyn Format<'a, TestContext<'a>>,
        rest: &dyn Format<'a, TestContext<'a>>,
    ) -> String {
        let options = PrinterOptions {
            print_width: PrintWidth::new(10),
            indent_style: IndentStyle::Space,
            indent_width: 2.try_into().unwrap(),
            ..PrinterOptions::default()
        };
        let root = test_format_with(|f| {
            let middle = best_fitting_variant(f, |f| {
                write!(f, [group(&content).should_expand(true).fits_last_line(true), rest]);
            });
            let expanded = best_fitting_variant(f, |f| token("expanded").fmt(f));
            let variants = ArenaVec::from_iter_in([middle, expanded], f);
            // SAFETY: There are two variants.
            f.write_element(FormatElement::BestFitting(unsafe {
                BestFittingElement::from_vec_unchecked(variants)
            }));
        });
        format_simple_with_options(allocator, &root, options).as_code().to_string()
    }

    #[test]
    fn fits_last_line_group_measures_the_line_it_ends_on() {
        let allocator = Allocator::default();
        let print = |body, rest| {
            print_fits_last_line(
                &allocator,
                &format_args!(token("{"), block_indent(&token(body)), token("}")),
                &token(rest),
            )
        };

        assert_eq!(print("body", ", fits"), "{\n  body\n}, fits");
        assert_eq!(print("a body too long", ", fits"), "{\n  a body too long\n}, fits");
        assert_eq!(print("body", ", too long"), "expanded");
    }

    /// Its end checks the line with a `Space` it ends with, which the end of a fill entry does not,
    /// so it has no flat summary to be skipped by.
    #[test]
    fn fits_last_line_group_ending_a_fill_item_counts_its_trailing_space() {
        let allocator = Allocator::default();
        let root = test_format_with(|f| {
            let item = test_format_with(|f| {
                write!(f, [token("a"), soft_line_break_or_space(), token("b"), space()]);
            });
            f.fill()
                .entry(&soft_line_break_or_space(), &group(&item).fits_last_line(true))
                .entry(&soft_line_break_or_space(), &token("c"))
                .finish();
        });
        let options =
            PrinterOptions { print_width: PrintWidth::new(3), ..PrinterOptions::default() };
        let printed = format_simple_with_options(&allocator, &root, options);

        assert_eq!(printed.as_code(), "a\nb\nc");
    }

    #[test]
    fn fits_last_line_group_counts_a_space_that_ends_a_line() {
        let allocator = Allocator::default();
        let print = |first| {
            print_fits_last_line(
                &allocator,
                &format_args!(token(first), space(), hard_line_break(), token("}")),
                &token(", x"),
            )
        };

        // A line the measurement goes on past still counts its pending `Space`
        assert_eq!(print("aaaaaaaaa"), "aaaaaaaaa\n}, x");
        assert_eq!(print("aaaaaaaaaa"), "expanded");
    }

    #[test]
    fn fits_last_line_group_measures_past_a_boundary_that_prints_a_suffix() {
        use crate::builders::line_suffix_boundary;

        let allocator = Allocator::default();
        let print = |measure_flat| {
            print_fits_last_line(
                &allocator,
                &test_format_with(|f| {
                    write!(
                        f,
                        [token("{"), hard_line_break(), token("a"), line_suffix(&token(" // c"))]
                    );
                    let tail =
                        test_format_with(|f| write!(f, [line_suffix_boundary(), token("b")]));
                    if measure_flat {
                        write!(f, [group(&tail).measure_flat()]);
                    } else {
                        write!(f, [tail]);
                    }
                    write!(f, [hard_line_break(), token("}")]);
                }),
                &token(", x"),
            )
        };

        // On a line the measurement skips, the boundary ends that line as the suffix prints,
        // whether the boundary is measured expanded or flat.
        assert_eq!(print(false), "{\na // c\nb\n}, x");
        assert_eq!(print(true), "{\na // c\nb\n}, x");
    }

    /// `open`, `content`, and `)`, breaking inside the parentheses.
    fn parenthesized<'a>(
        open: &'static str,
        content: &'static str,
    ) -> impl Format<'a, TestContext<'a>> {
        test_format_with(move |f| {
            write!(
                f,
                [group(&format_args!(
                    token(open),
                    indent(&format_args!(soft_line_break(), token(content))),
                    soft_line_break(),
                    token(")")
                ))]
            );
        })
    }

    /// `f(aaaa)` and `tail`, with `f(aaaa)` as the first operand.
    fn operands<'a>(tail: &'static str) -> impl Format<'a, TestContext<'a>> {
        test_format_with(move |f| {
            write!(
                f,
                [group(&format_args!(
                    group(&parenthesized("f(", "aaaa")).first_operand(),
                    soft_line_break_or_space(),
                    token(tail)
                ))]
            );
        })
    }

    /// Writes `code` after an operator, with the line break before it in a
    /// group `id` that tries layouts.
    fn write_after_operator<'a>(
        f: &mut crate::Formatter<'_, 'a, TestContext<'a>>,
        id: crate::GroupId,
        code: &impl Format<'a, TestContext<'a>>,
        nests_layouts: bool,
    ) {
        use crate::builders::indent_if_group_breaks;

        let line_break = soft_line_break_or_space();
        let line_break = indent(&line_break);
        write!(
            f,
            [
                group(&line_break)
                    .with_group_id(Some(id))
                    .tries_layouts()
                    .nests_layouts(nests_layouts),
                indent_if_group_breaks(code, id)
            ]
        );
    }

    /// Prints `x = <code>;` at `width`, with a group that tries layouts after
    /// the `=`, nesting those of `code` with `nests_layouts`.
    fn print_assignment<'a>(
        allocator: &'a Allocator,
        width: u32,
        code: &impl Format<'a, TestContext<'a>>,
        nests_layouts: bool,
    ) -> String {
        let content = test_format_with(|f| {
            let id = f.state().group_id("operator_line");
            write!(f, [token("x =")]);
            write_after_operator(f, id, code, nests_layouts);
            write!(f, [token(";")]);
        });
        let content = test_format_with(|f| write!(f, [group(&content)]));
        let options =
            PrinterOptions { print_width: PrintWidth::new(width), ..PrinterOptions::default() };
        format_simple_with_options(allocator, &content, options).as_code().to_string()
    }

    /// Prints `x = f(aaaa) && b;` at `width`, with `f(aaaa)` as the first
    /// operand of the code after the `=`.
    fn print_layouts(width: u32) -> String {
        print_assignment(&Allocator::default(), width, &operands("&& b"), false)
    }

    /// Prints `x = (pp) -> f(aaaa) && bbbbbbbbbb;` at `width`, with the group
    /// after the `=` nesting the layouts of the group after the `->`, and
    /// `(pp)` and `f(aaaa)` as first operands.
    fn print_nested_layouts(width: u32) -> String {
        let lambda = test_format_with(|f| {
            let id = f.state().group_id("arrow_line");
            write!(f, [group(&parenthesized("(", "pp")).first_operand(), token(" ->")]);
            write_after_operator(f, id, &operands("&& bbbbbbbbbb"), false);
        });
        print_assignment(&Allocator::default(), width, &lambda, true)
    }

    #[test]
    fn a_group_that_nests_layouts_tries_each_nested_layout_on_its_line_and_then_the_next() {
        // 1. Lambda on the operator's line, body on one line.
        assert_eq!(print_nested_layouts(34), "x = (pp) -> f(aaaa) && bbbbbbbbbb;");
        // 1. Lambda on the next line, before its body moves below the `->`.
        assert_eq!(print_nested_layouts(32), "x =\n  (pp) -> f(aaaa) && bbbbbbbbbb;");
        // 2. Lambda on the operator's line, body below on one line.
        assert_eq!(print_nested_layouts(24), "x = (pp) ->\n  f(aaaa) && bbbbbbbbbb;");
        // 3. Lambda on the operator's line, body beside, breaking.
        assert_eq!(print_nested_layouts(19), "x = (pp) -> f(aaaa)\n&& bbbbbbbbbb;");
        // 3. Lambda on the next line, before its body moves below the `->`.
        assert_eq!(print_nested_layouts(17), "x =\n  (pp) -> f(aaaa)\n  && bbbbbbbbbb;");
        // 4. Lambda on the operator's line, body below, breaking.
        assert_eq!(print_nested_layouts(11), "x = (pp) ->\n  f(aaaa)\n  && bbbbbbbbbb;");
        // 6. Lambda on the next line, body below with its first operand broken.
        assert_eq!(
            print_nested_layouts(10),
            "x =\n  (pp) ->\n    f(\n      aaaa\n    )\n    && bbbbbbbbbb;"
        );
        // None fits: the lambda's parameters break on the operator's line.
        assert_eq!(print_nested_layouts(8), "x = (\n  pp\n) -> f(\n  aaaa\n)\n&& bbbbbbbbbb;");
    }

    /// Prints `c(g(a), (pp) -> f(aaaa) && bbbbbbbbbb);` at `width`, with the
    /// group around `c(g(a), ` nesting the layouts of the group after the
    /// `->`, which is expanded while the group around `c(` is flat.
    fn print_nested_layouts_after_lines(width: u32) -> String {
        let content = test_format_with(|f| {
            let id = f.state().group_id("arguments");
            let arrow = f.state().group_id("arrow_line");
            let lambda = |expand: bool| {
                test_format_with(move |f| {
                    write!(
                        f,
                        [
                            token("(pp) ->"),
                            group(&indent(&soft_line_break_or_space()))
                                .with_group_id(Some(arrow))
                                .tries_layouts()
                                .should_expand(expand),
                            indent_if_group_breaks(&operands("&& bbbbbbbbbb"), arrow)
                        ]
                    );
                })
            };
            let leading = test_format_with(|f| {
                write!(
                    f,
                    [
                        soft_line_break(),
                        parenthesized("g(", "a"),
                        token(","),
                        soft_line_break_or_space()
                    ]
                );
            });
            let (on_call_line, on_own_line) = (lambda(true), lambda(false));
            let lambda = test_format_with(|f| {
                write!(
                    f,
                    [
                        if_group_fits_on_line(&on_call_line).with_group_id(Some(id)),
                        if_group_breaks(&on_own_line).with_group_id(Some(id))
                    ]
                );
            });
            write!(
                f,
                [
                    group(&format_args!(token("c("), indent(&leading)))
                        .with_group_id(Some(id))
                        .tries_layouts()
                        .nests_layouts(true),
                    group(&format_args!(indent_if_group_breaks(&lambda, id), soft_line_break()))
                        .should_expand(true),
                    token(");")
                ]
            );
        });
        let options =
            PrinterOptions { print_width: PrintWidth::new(width), ..PrinterOptions::default() };
        format_simple_with_options(&Allocator::default(), &content, options).as_code().to_string()
    }

    #[test]
    fn a_group_that_nests_layouts_measures_its_lines_and_an_expanded_nested_group_broken() {
        let own_line = |lambda: &str| format!("c(\n  g(a),\n  {lambda}\n);");
        // 1. Lambda on its own line: flat, the nested group would start its body below.
        assert_eq!(print_nested_layouts_after_lines(40), own_line("(pp) -> f(aaaa) && bbbbbbbbbb"));
        // 2. Lambda on the line of `c(`, body below on one line.
        assert_eq!(
            print_nested_layouts_after_lines(23),
            "c(g(a), (pp) ->\n  f(aaaa) && bbbbbbbbbb\n);"
        );
        // 3. Lambda on its own line, body beside, breaking.
        assert_eq!(
            print_nested_layouts_after_lines(17),
            own_line("(pp) -> f(aaaa)\n  && bbbbbbbbbb")
        );
        // 4. Lambda on the line of `c(`, body below, breaking.
        assert_eq!(
            print_nested_layouts_after_lines(15),
            "c(g(a), (pp) ->\n  f(aaaa)\n  && bbbbbbbbbb\n);"
        );
        // 4. Lambda on its own line, where `g(a)` breaks on lines of its own.
        assert_eq!(
            print_nested_layouts_after_lines(11),
            own_line("(pp) ->\n    f(aaaa)\n    && bbbbbbbbbb")
        );
    }

    #[test]
    fn a_group_that_tries_layouts_takes_the_first_that_fits() {
        // 1. On the operator's line, on one line.
        assert_eq!(print_layouts(17), "x = f(aaaa) && b;");
        // 2. On the next line, on one line.
        assert_eq!(print_layouts(15), "x =\n  f(aaaa) && b;");
        // 3. From the operator's line, breaking inside.
        assert_eq!(print_layouts(11), "x = f(aaaa)\n&& b;");
        // 4. From the next line, breaking inside, as the first operand stays on one line:
        // `x = f(` would fit.
        assert_eq!(print_layouts(9), "x =\n  f(aaaa)\n  && b;");
        // 5. As 3, with the first operand broken.
        assert_eq!(print_layouts(6), "x = f(\n  aaaa\n)\n&& b;");
        // 6. As 4, with the first operand broken.
        assert_eq!(print_layouts(5), "x =\n  f(\n    aaaa\n  )\n  && b;");
    }

    /// `f(<argument>)`, whose argument orders the layouts of the group `id`.
    fn ordering_call<'a>(
        id: crate::GroupId,
        argument: &'static str,
    ) -> impl Format<'a, TestContext<'a>> {
        use crate::builders::orders_layouts;

        test_format_with(move |f| {
            write!(f, [token("f"), orders_layouts(id, 2, &parenthesized("(", argument))]);
        })
    }

    #[test]
    fn content_wider_than_the_line_before_it_takes_the_third_layout_before_the_second() {
        let print = |argument| {
            let statement = test_format_with(|f| {
                let id = f.state().group_id("operator_line");
                write!(f, [token("xx =")]);
                write_after_operator(f, id, &ordering_call(id, argument), false);
                write!(f, [token(";")]);
            });
            let statement = group(&statement);
            let block = test_format_with(|f| {
                write!(f, [token("{"), indent(&format_args!(hard_line_break(), statement))]);
            });
            let options =
                PrinterOptions { print_width: PrintWidth::new(13), ..PrinterOptions::default() };
            format_simple_with_options(&Allocator::default(), &block, options).as_code().to_string()
        };
        // As wide as `xx =`, without its indention.
        assert_eq!(print("aaaa"), "{\n  xx =\n    f(aaaa);");
        assert_eq!(print("aaaaa"), "{\n  xx = f(\n    aaaaa\n  );");
    }

    #[test]
    fn a_nested_group_compares_its_content_with_the_line_before_it() {
        let print = |argument| {
            let lambda = test_format_with(|f| {
                let id = f.state().group_id("arrow_line");
                write!(f, [token("pp ->")]);
                write_after_operator(f, id, &ordering_call(id, argument), false);
            });
            print_assignment(&Allocator::default(), 20, &lambda, true)
        };
        // As wide as `x = pp ->`, on the operator's line, then wider.
        assert_eq!(print("aaaaaaaaa"), "x = pp ->\n  f(aaaaaaaaa);");
        assert_eq!(print("aaaaaaaaaa"), "x = pp -> f(\n  aaaaaaaaaa\n);");
    }

    /// Prints `<call>pp -> f(<argument>));` at width 16, with the group around
    /// `call` nesting the layouts of the group after the `->`. Where the first
    /// breaks, the second keeps the order of its layouts with `keeps_order`.
    fn print_only_lambda(
        call: &'static str,
        argument: &'static str,
        line_first: bool,
        keeps_order: bool,
    ) -> String {
        let content = test_format_with(|f| {
            let id = f.state().group_id("argument");
            let arrow = f.state().group_id("arrow_line");
            let lambda = |keeps_order: bool| {
                test_format_with(move |f| {
                    let line = soft_line_break_or_space();
                    let line = indent(&line);
                    write!(
                        f,
                        [
                            token("pp ->"),
                            group(&line)
                                .with_group_id(Some(arrow))
                                .tries_layouts()
                                .keeps_order(keeps_order),
                            indent_if_group_breaks(&ordering_call(arrow, argument), arrow)
                        ]
                    );
                })
            };
            let (on_call_line, on_own_line) = (lambda(false), lambda(keeps_order));
            let lambda = test_format_with(|f| {
                write!(
                    f,
                    [
                        if_group_fits_on_line(&on_call_line).with_group_id(Some(id)),
                        if_group_breaks(&on_own_line).with_group_id(Some(id))
                    ]
                );
            });
            write!(
                f,
                [
                    group(&format_args!(token(call), indent(&soft_line_break())))
                        .with_group_id(Some(id))
                        .tries_layouts()
                        .nests_layouts(true)
                        .tries_line_first(line_first),
                    indent_if_group_breaks(&lambda, id),
                    token(");")
                ]
            );
        });
        let options =
            PrinterOptions { print_width: PrintWidth::new(16), ..PrinterOptions::default() };
        format_simple_with_options(&Allocator::default(), &content, options).as_code().to_string()
    }

    #[test]
    fn a_group_that_tries_its_line_first_stays_flat_where_the_nested_content_fits() {
        let print = |argument, line_first| print_only_lambda("cc(", argument, line_first, false);
        assert_eq!(print("aaa", false), "cc(\n  pp -> f(aaa));");
        assert_eq!(print("aaa", true), "cc(pp ->\n  f(aaa));");
        // As wide as `cc(pp ->`, then wider.
        assert_eq!(print("aaaaaaaa", true), "cc(pp ->\n  f(aaaaaaaa));");
        assert_eq!(print("aaaaaaaaa", true), "cc(pp -> f(\n  aaaaaaaaa\n));");
    }

    #[test]
    fn a_group_that_keeps_the_order_of_its_layouts_ignores_the_width() {
        // The argument is wider than `pp ->`.
        let print = |keeps_order| print_only_lambda("cccccccccccc(", "aaaaaaa", true, keeps_order);
        assert_eq!(print(false), "cccccccccccc(\n  pp -> f(\n    aaaaaaa\n  ));");
        assert_eq!(print(true), "cccccccccccc(\n  pp ->\n    f(aaaaaaa));");
    }

    /// Writes `<head>.g(<argument>)` in a group that breaks into flat lines
    /// before `.g`, with `head` as its first operand.
    fn write_flat_lines<'a>(
        f: &mut crate::Formatter<'_, 'a, TestContext<'a>>,
        head: &dyn Format<'a, TestContext<'a>>,
        argument: &'static str,
    ) {
        use crate::builders::{if_group_breaks, indent_if_group_breaks};

        let id = f.state().group_id("lines");
        let tail = test_format_with(|f| {
            let line = soft_line_break();
            write!(f, [if_group_breaks(&line).with_group_id(Some(id))]);
            write!(f, [parenthesized(".g(", argument)]);
        });
        let lines = test_format_with(|f| {
            write!(f, [group(&head).first_operand(), indent_if_group_breaks(&tail, id)]);
        });
        write!(f, [group(&lines).with_group_id(Some(id)).breaks_into_flat_lines()]);
    }

    /// Prints `f(aaaa).g(<argument>);` at `width`.
    fn print_flat_lines(width: u32, argument: &'static str) -> String {
        let content = test_format_with(|f| {
            write_flat_lines(f, &parenthesized("f(", "aaaa"), argument);
            write!(f, [token(";")]);
        });
        let options =
            PrinterOptions { print_width: PrintWidth::new(width), ..PrinterOptions::default() };
        format_simple_with_options(&Allocator::default(), &content, options).as_code().to_string()
    }

    #[test]
    fn a_group_that_breaks_into_flat_lines_breaks_only_where_each_line_fits() {
        assert_eq!(print_flat_lines(16, "bbbb"), "f(aaaa).g(bbbb);");
        assert_eq!(print_flat_lines(11, "bbbb"), "f(aaaa)\n  .g(bbbb);");
        // `  .g(bbbb);` does not fit, so the groups inside break as they would
        // without the group: `f(aaaa).g(` fits.
        assert_eq!(print_flat_lines(10, "bbbb"), "f(aaaa).g(\n  bbbb\n);");
        assert_eq!(print_flat_lines(9, "bbbb"), "f(\n  aaaa\n).g(\n  bbbb\n);");
    }

    /// Prints `x = ffff().g(bbbbbbbbbbbb);` at `width`, with the group after
    /// the `=` trying layouts.
    fn print_flat_lines_layouts(width: u32) -> String {
        let code = test_format_with(|f| write_flat_lines(f, &token("ffff()"), "bbbbbbbbbbbb"));
        print_assignment(&Allocator::default(), width, &code, false)
    }

    #[test]
    fn a_layout_measures_a_group_that_breaks_into_flat_lines_as_it_prints() {
        // 1. On the operator's line, on one line.
        assert_eq!(print_flat_lines_layouts(27), "x = ffff().g(bbbbbbbbbbbb);");
        // 2. On the next line, on one line.
        assert_eq!(print_flat_lines_layouts(25), "x =\n  ffff().g(bbbbbbbbbbbb);");
        // 3. From the operator's line, broken into flat lines.
        assert_eq!(print_flat_lines_layouts(24), "x = ffff()\n  .g(bbbbbbbbbbbb);");
        // 5. `  .g(bbbbbbbbbbbb);` does not fit, so the first line runs to `.g(`.
        assert_eq!(print_flat_lines_layouts(18), "x = ffff().g(\n  bbbbbbbbbbbb\n);");
        // 6. `x = ffff()` fits, but `x = ffff().g(` does not.
        assert_eq!(print_flat_lines_layouts(12), "x =\n  ffff().g(\n    bbbbbbbbbbbb\n  );");
    }

    struct FormatArrayElements<'a> {
        items: Vec<&'a dyn Format<'a, TestContext<'a>>>,
    }

    impl<'a> Format<'a, TestContext<'a>> for FormatArrayElements<'a> {
        fn fmt(&self, f: &mut crate::Formatter<'_, 'a, TestContext<'a>>) {
            write!(
                f,
                [group(&format_args!(
                    token("["),
                    soft_block_indent(&format_args!(
                        test_format_with(|f| {
                            f.join_with(format_args!(token(","), soft_line_break_or_space()))
                                .entries(&self.items);
                        }),
                        if_group_breaks(&token(",")),
                    )),
                    token("]")
                ))]
            );
        }
    }

    /// Test-only `format_with` closure adapter.
    fn test_format_with<'a, T>(closure: T) -> TestFormatWith<T>
    where
        T: Fn(&mut crate::Formatter<'_, 'a, TestContext<'a>>),
    {
        TestFormatWith { closure }
    }

    struct TestFormatWith<T> {
        closure: T,
    }

    impl<'a, T> Format<'a, TestContext<'a>> for TestFormatWith<T>
    where
        T: Fn(&mut crate::Formatter<'_, 'a, TestContext<'a>>),
    {
        fn fmt(&self, f: &mut crate::Formatter<'_, 'a, TestContext<'a>>) {
            (self.closure)(f);
        }
    }
}
