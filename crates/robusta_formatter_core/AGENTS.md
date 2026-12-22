# Coding agent guides for `crates/robusta_formatter_core`

## Overview

Language-agnostic formatting infrastructure: the IR and the printer.

The crate knows nothing about Java. Syntax, comment placement, and trivia decisions belong to `robusta_formatter`, which builds the IR this crate prints.

### The IR (`Document`) and pipeline

Formatting happens in two stages:

1. `robusta_formatter` walks the AST and writes `FormatElement`s through a `Formatter`, using the `builders` and the `write!`, `format_args!`, and `best_fitting!` macros
2. `Document::print` hands the elements and `PrinterOptions` to the printer, which chooses line breaks, indentation, and group modes

`Document::print`, `Document::print_with_indent`, and the `Formatted` methods that call them are the only ways to print. The `Printer` is private to the crate.

The meaning of each element lives in the rustdocs of [`src/write/builders.rs`](src/write/builders.rs) and [`src/write/macros.rs`](src/write/macros.rs): the line modes (`soft_line_break`, `soft_line_break_or_space`, `hard_line_break`, `empty_line`, `literal_line_break`), the tags (`group`, `indent`, `align`, `fill`, conditional content), and `best_fitting!`.

An indentation tag acts on the line breaks inside it, not on its content: a line takes the indentation in force at the break that starts it. Put a break inside the `indent` or `align` whose indentation the next line should have.

The printer settles a group's expansion when it first reaches the group (`format_element/flat.rs`). It expands each group holding an expanded group, a forced line break, a multiline `Text`, or `expand_parent`, and each group around that one:

- `text(..).without_expand_parent()` prints a multiline `Text` without expanding the groups around it
- `hard_line_break().without_expand_parent()` prints a line break without expanding the groups around it
- A `best_fitting!` element is a boundary: an expanded variant does not expand the groups around it
- `group(..).expand_alone()` is a boundary too: it prints expanded without expanding the groups around it
- A `fits_all_lines` group is not expanded by its own forced line breaks

A `Text` is measured when it is written, and the printer fits it by its display width up to the first line break (`text_width`): characters count by `unicode-width`, and a tab counts as the indent width. A `token` is ASCII without tabs or line breaks, so its width is its length.

A `Text` breaks lines with `\n` only, and `text` debug-asserts that it holds no `\r`. Text printed as written in the source goes through `normalize_newlines` first. The printer writes the configured `LineEnding` at every line break.

### The printer never trims

Trailing whitespace stays out of the output because the printer holds a space or an indentation pending until visible content claims it, not because a pass removes it:

- At an ordinary line break (`hard_line_break`, `empty_line`, or a soft line in a broken group), a pending space is dropped, and the next line's indentation stays pending, so a line left empty gets none
- `literal_line_break` writes the pending indentation and space as they are, prints its newline even on an empty line, and starts the next line at the `mark_as_root` indentation, column 0 without one
- A multiline `Text` prints each of its lines as written, and every line after the first starts at column 0
- `line_indent` writes the pending indentation and space, then the indentation a line starting there would take, so its emitter writes content after it

The emitter writes `Text` and `token` content already trimmed.

### Choosing a staging buffer

Every `Formatter` of a format run writes into one element stack, which the `FormatState` owns. The stack lives in the arena. The root formatter's elements, at the bottom of the stack, become the document without a copy; what a nested formatter stages on top of them leaves as an exactly-sized copy.

The arena never frees memory before the format run ends, so each allocation a growing vector outgrows stays behind: reserve the root's room up front.

Pick by what you're building:

- The root document, which `Document::new` takes: `Formatter::with_capacity` (or `Formatter::new`), finished with `Formatter::into_vec`
  - `robusta_formatter`'s `format_node` reserves one element for every two and a half bytes of source
- Staging of unknown length: `Formatter::intern` for one element, or `Formatter::format_to_vec` for an exactly-sized vector
  - A nested formatter appends past its parent's elements and drains them before the parent writes again; the exclusive borrow of the state enforces that order
  - `best_fitting_variant` already stages a `best_fitting!` variant this way
- A sequence of known length: build it exactly sized, for example with `robusta_allocator::Vec::from_iter_in`

Interning does not share content with every walk over the IR. `Formatter::intern` returns a single element as it is, without an `Interned` wrapper, and the printer's group analysis (`format_element/flat.rs`) remembers its answer per group. A single element, such as an inner `best_fitting!`, written into both variants of a `best_fitting!` is walked once per variant, twice as often for each level of nesting. Prefer one group with conditional content to copying children into variants: `Interned` content written for both modes of a group with an id is walked once, by the group analysis and by `will_break`, and what the printer leaves out is skipped without walking it. The exception is content with a forced break that an `expand_alone` or `fits_all_lines` group keeps from expanding the groups around it: the group analysis walks it at every reference.

### Generic context design

The core is generic over a context that the consumer supplies, which keeps it language-agnostic:

- `FormatContext` gives the options and the source text, and has no lifetime parameter
  - The allocator lives on `FormatState`, so the arena lifetime stays out of the trait
- `FormatOptions` exposes the four printer inputs: `IndentStyle`, `IndentWidth`, `LineWidth`, and `LineEnding`
  - `as_print_options()` turns them into `PrinterOptions`; Java's `Options` implements the trait beside its own settings
- `Format<'ast, C>`, `FormatState<'ast, C>`, `Formatted<'ast, C>`, and `Formatter<'buf, 'ast, C>` are generic over the context `C`
  - Bounds on `C` go on `impl` blocks, never on struct definitions
  - `robusta_formatter` supplies `JavaFormatContext` and names its formatter `JavaFormatter`

## What belongs in core (the boundary)

A type or function belongs here only when it fits one of two areas; anything else belongs in `robusta_formatter`.

- The engine: the IR, the printer, and the option types the printer reads
  - Split by pipeline stage: `write/` builds the IR, `format_element/` holds the IR and the `Formatted` result, and `printer/` prints, knowing only `PrinterOptions`
  - `context/` sits beside them as the contract with the consumer: `FormatContext`, `FormatOptions`, and the core option types

Admission: the printing phase uses it. Being useful to the Java formatter is not a reason on its own.

- `source/`: `SourceText`, mechanical access to the source at `u32` UTF-8 byte offsets, such as slicing and raw-byte lookups

Admission: it makes no output decision. A question whose answer depends on Java's lexical rules, such as what counts as a line terminator, white space, or a comment, is answered in `robusta_formatter` (its `source_text.rs`), never by a parameter that encodes them here.

Java policy stays out: comment rules, layout rules, and Java options are the consumer's.

## Verification

The crate's own tests are unit tests beside the code, mostly the printer's in `src/printer/mod.rs` and the write path's in `src/write/write_path_tests.rs`. The Java formatter's tests exercise it end to end, through inline cases in `crates/robusta_formatter/tests/format/` and paired fixtures in `crates/robusta_formatter/tests/fixtures/java/`.

Run both suites after changing the printer or the IR:

```sh
cargo test -p robusta_formatter_core
cargo test -p robusta_formatter
```

Run a focused case by test name:

```sh
cargo test -p robusta_formatter_core literal_line_break
cargo test -p robusta_formatter --test format layout_width
```
