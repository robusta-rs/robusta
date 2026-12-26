# Coding agent guides for `crates/robusta_formatter`

Follow [`../robusta_formatter_core/AGENTS.md`](../robusta_formatter_core/AGENTS.md) for the IR and the printer; this file holds only the Java side.

## Overview

The Java formatter walks a parsed `CompilationUnit` and builds the IR that `robusta_formatter_core` prints (`format_node` in `src/lib.rs`).

- Each node's layout is its `FormatWrite::write` in `src/print/`, on an `AstNode` view that knows the node's parent (`src/ast_nodes/`)
- The `Format` implementations under `src/ast_nodes/generated/` come from [`tasks/ast_tools/src/generators/formatter/`](../../tasks/ast_tools/src/generators/formatter/); run `just ast` after changing the generator or the AST

## Java formatter specific features

### Sort imports (`ir_transform/sort_imports/`)

- `print/import_declaration.rs` formats each import of a run, then `sort_imports_chunk` reorders their formatted elements in place
- The configured order is `ImportOrder` in `ir_transform/sort_imports/options.rs`, and `import_sort_key` places an import in it
- The rustdoc of `sort_imports_chunk` says which comments move with an import

### Format Javadoc (`formatter/javadoc/`)

- `robusta_javadoc` finds a comment's tags; this module parses its HTML or Markdown into blocks and lays them out
- See `tests/format/javadoc.rs` for the covered behavior, and `tests/format/javadoc/embedded.rs` for Java inside comments
- Runs only when `Options::javadoc` is set
- A rewrite at print time: the comment printer in `formatter/trivia.rs` hands each comment that `Comments::should_format_javadoc` accepts to `format_javadoc_comment` ([`src/formatter/javadoc/mod.rs`](src/formatter/javadoc/mod.rs))
  - A traditional `/** */` comment starts at `format_traditional`, with its blocks in `blocks.rs` and their HTML layout in `html.rs`
  - A Markdown `///` comment starts at the `JavadocKind::Markdown` arm, with its blocks in `markdown/`
- Java code inside a comment is formatted afterwards, by `format_embedded` ([`src/formatter/javadoc/embedded.rs`](src/formatter/javadoc/embedded.rs))
  - It runs on the printed output, once host layout has fixed the comment's indentation and so the snippet's width
  - It formats each snippet as Java again, keeping the snippet's imports in their order

## Comments

Comments are not attached to nodes. Each node asks the parser's sorted comment table for its comments by source position while it prints, and every comment prints once, in source order.

- [`src/formatter/comments.rs`](src/formatter/comments.rs) holds the queries; its module docs explain the cursor, leading, trailing, and dangling comments, and when a layout decision asks the position-based queries instead
- [`src/formatter/trivia.rs`](src/formatter/trivia.rs) holds the passes that print what the queries return
- Each generated `fmt` prints its node's leading and trailing comments around `write`, through `format_leading_comments` and `format_trailing_comments` in [`src/ast_nodes/impls/ast_nodes.rs`](src/ast_nodes/impls/ast_nodes.rs)
  - `Comments::is_quiet` skips both when no pending comment is near the node
  - A node whose own printer or parent places its comments is listed, with the reason, in `AST_NODE_WITHOUT_PRINTING_COMMENTS_LIST` in the generator's `format.rs`

To trace where a comment prints, start at the generated `fmt` of the nodes before and after it, then the printer of their parent.

## Verification

[`tests/format.rs`](tests/format.rs) runs every case, organized by grammar and layout area under `tests/format/`:

- Inline snapshots for focused cases, in the area's module
- Paired fixtures for larger cases: `tests/fixtures/java/<group>/<case>.java` beside `<case>.expected.java`, declared in the area's `fixture_tests!` block, which the `formatter_contract` test checks against the files

Cases format through the helpers in [`tests/fixtures/mod.rs`](tests/fixtures/mod.rs), which check the output against the formatter contract (`JavaHarness::check_output`). The helpers' rustdocs say which one pins a second pass that differs in the expected output and which one fails on it.

```sh
cargo test -p robusta_formatter
# Run a subset by module path
cargo test -p robusta_formatter --test format comments_trivia::
```
