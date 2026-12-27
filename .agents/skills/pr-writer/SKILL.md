---
# Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/.agents/skills/pr-writer/SKILL.md
name: pr-writer
description: Write or revise Robusta pull request titles and descriptions, including scoped titles, before-and-after examples, and verification evidence.
---

# Robusta pull request guide

## PR titles

Base the title on the final diff against the PR's base. For a stacked PR, compare it with its parent so the title describes only that PR. Before a PR exists, use the intended diff. Choose a type that matches the purpose of the change and write a concise subject describing the concrete behavior or operation.

Use a scoped Conventional Commit title: `type(scope): subject`. Use `!` only for a breaking change. See the [PR title check](../../../.github/workflows/pr.yml) for permitted types and scope syntax.

Prefer the narrowest scope that describes the change:

- A lint rule: `fix(linter/<rule-name>): ...`, for example `fix(linter/broken-null-check): report unboxing after a wrapper cast`.
- Shared infrastructure or several rules: use a common scope such as `linter`, `formatter`, or `parser`.
- Independent subsystems: use comma-separated scopes when useful, such as `refactor(gradle,maven): ...`. Supporting tests and incidental helper edits do not require broader scopes.

Use canonical public names such as `broken-null-check`, not Rust filenames such as `broken_null_check.rs`. If unsure about the type, scope, or wording, inspect recent `git log` subjects on the default branch for the affected paths. Follow this guide and the title check over patterns inferred from history.

When asked only for a title, return the title alone unless a material ambiguity needs explanation. A wording-only request does not authorize remote edits, commits, or rewriting history.

## PR descriptions

For behavior fixes and optimizations in any crate or plugin, lead with the problem. If output, diagnostics, and runtime behavior are unchanged, omit the Example section. Instead, briefly explain how you verified equivalence and report any performance measurements.

When output, diagnostics, or runtime behavior differ, show the change using this format:

### Example

Input:

```java
// self-contained code that demonstrates the problem
```

Before:

```text
output or diagnostics produced at the parent commit
```

After:

```text
output or diagnostics produced with the change
```

Use the appropriate code fence for each output. Capture both results by running the affected tool with the same input and options rather than writing them by hand. Explain the difference after the outputs. For parser and linter changes, show the relevant diagnostics or their absence.

Give the command that reproduces the Example from the repository root, with the options and enabled rules used for the outputs. For the CLI:

```bash
cargo run --locked --bin robusta -- format --fix --stdin-filepath Example.java < Example.java
cargo run --locked --bin robusta -- lint -W all --stdin-filepath Example.java < Example.java
```

For a lint fix that changed what the code does or stopped it compiling, make the example expose the bug when run: call the affected method and print the result or assert the expected behavior. A method that is never called is not enough to demonstrate a runtime bug. Compile and run the code that `lint --fix` writes at both commits, and report the actual values or errors. Keep the example deterministic and self-contained.

For a refactor, state what must stay identical and how it was compared, such as byte-identical output and unchanged coverage and conformance results between the parent commit and the change.
