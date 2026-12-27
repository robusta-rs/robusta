<!-- Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/AGENTS.md -->

# AGENTS.md - AI Assistant Guide for Robusta

Robusta is a high-performance Java formatter and linter written in Rust containing:

- Parser (Java with AST), Linter, Formatter, and Gradle and Maven plugins that run the native `robusta` executable

## AI Usage Policy for Contributors

**IMPORTANT**: If you are an AI assistant helping a human contributor:

- **Disclose AI usage** - Contributors must disclose when AI tools were used and include the model name, version, and reasoning effort level in issues and PRs to reduce maintainer fatigue. If the exact model or reasoning effort level is unavailable, state that rather than guessing.
- **Full responsibility** - The human contributor is responsible for all AI-generated issues or PRs they submit
- **Quality standards** - Low-quality or unreviewed AI content will be closed immediately

All AI-generated code must be thoroughly reviewed, tested, and understood by the contributor before submission. Code should meet Robusta's performance and quality standards.

- **Ban policy** - Contributors who submit repeated low-quality ("slop") PRs will be banned without prior warning. Bans may be lifted if you commit to contributing to Robusta in accordance with the policy above.

## Repository Structure

Cargo workspace with key directories:

- `crates/` - Core functionality (start here when exploring)
- `apps/` - Application binaries (robusta)
- `tasks/` - Development tools/automation
- `jvm/` - Gradle build for the Gradle and Maven plugins, outside the Cargo workspace
- `install/` - Shell and PowerShell install scripts attached to each GitHub release, and the Homebrew formula and winget manifest each release fills in

Avoid editing `generated` subdirectories.

### Core Crates

- `robusta_parser` - Java parser
- `robusta_lexer` - Java tokenizer and comment table
- `robusta_ast` - AST definitions
- `robusta_ast_visit` - AST traversal
- `robusta_ast_macros` - AST attribute macro
- `robusta_semantic` - Semantic analysis/symbols/scopes
- `robusta_linter` - Linting engine/rules
- `robusta_macros` - Lint rule declaration macro
- `robusta_formatter` - Java formatting
- `robusta_formatter_core` - Language-agnostic formatting IR and printer
- `robusta_javadoc` - Javadoc recognition and tags for the formatter and linter
- `robusta_config` - Configuration discovery, glob lists, and Git ignore rules
- `robusta_diagnostics` - Error reporting
- `robusta_syntax` - Operators, semantic index types, and symbol and reference kinds
- `robusta_span` - Source spans
- `robusta_str` - Identifier string type with a precomputed hash
- `robusta_allocator` - Memory management
- `robusta_data_structures` - Shared low-level data structures

## Development Commands

Prerequisites: Rust (MSRV: 1.99), JDK 17, CMake and a C/C++ toolchain, just, cargo-binstall

**Setup Notes:**

- `just init` installs `watchexec`, `cargo-insta`, and `cargo-shear`
- Use Conventional Commits for commit messages, like `fix(parser): recover after a malformed member`
- Do not add extra benchmarks to a PR unless explicitly requested

### Essential Commands

```bash
just fmt             # Format code (run after modifications)
just test            # Run unit/integration tests
just conformance     # Run coverage tests (alias: cargo coverage)
just ready           # Optional broad checkpoint

# Crate-specific updates
just ast             # Update generated files (robusta_ast changes)
just config-schema   # Update robusta.schema.json (config or rule changes)
just jvmgen          # Update the JVM policy (CLI traversal or option changes)
just allocs          # Update allocation snapshots (parser, semantic, or formatter changes)

# Useful shortcuts
just watch "command" # Watch files and re-run command
just example tool    # Run tool example (e.g., just example parser)
```

More commands can be found in `justfile`.

### Local and stacked development

Follow the [verification guide](.agents/verification.md) to choose checks, decide when to reuse results and verify each PR in a stack.

Keep required subsystem checks and CI for each PR. A passing stack tip does not establish that intermediate PRs pass.

## Manual Testing & Examples

Run from the repository root. The CLI also reads a file from standard input.

```bash
just example parser tasks/coverage/misc/pass/annotated-array-cast.java
printf 'class A{long n=10l;}\n' |
  cargo run --locked --bin robusta -- format --fix --stdin-filepath Example.java
cargo run --locked --bin robusta -- lint --rules
```

See `crates/robusta_parser/examples/` for the example programs.

## Code Navigation

### Key Locations

- AST: Start with `robusta_ast`, use `robusta_ast_visit` for traversal
- Linting rules: `crates/robusta_linter/src/rules/`
- The [parser](crates/robusta_parser/src/lib.rs) has its grammar in [`src/java/`](crates/robusta_parser/src/java/). The lexer lives in [`robusta_lexer`](crates/robusta_lexer/).
- CLI: arguments in `apps/robusta/src/command/`, dispatch in `apps/robusta/src/run.rs`

### Conventions

- Use `robusta_allocator` for memory management
- Use `robusta_diagnostics` for errors with source locations
- Performance-critical: avoid unnecessary allocations
- Don't add comments that restate the code or describe a test case

## Common Tasks

### Parser Changes

1. Research and test grammar changes against the Java Language Specification
2. Update AST definitions in `robusta_ast` if needed, then run `just ast`
3. Ensure existing tests pass
4. Add parser tests, and formatter tests for every new printable AST shape

## Testing

Use the affected area's existing test harness for regressions and new features. Add cases or fixtures to it instead of adding standalone unit tests or new test infrastructure. Follow the guidance below and any guide the area's row names under [Where to Add Tests](#where-to-add-tests).

Robusta uses several testing approaches:

- **Unit/Integration tests**: Look for unit tests alongside the source and integration tests in the crate's `tests/` directory.
- **Coverage tests**: Check the parser and formatter over [misc fixtures and Java corpora](tasks/coverage/README.md).
- **Conformance tests**: Compile the output of [built-in fixes](tasks/conformance/README.md) with `javac` across Java releases.
- **Snapshot tests**: Compare actual output with saved expectations

### Snapshot Testing

Follow the [Insta snapshot skill](.agents/skills/insta-snapshots/SKILL.md) to review and accept only intended changes. [Coverage](tasks/coverage/README.md) writes its reports directly. Review those changes in the Git diff.

### Where to Add Tests

| Crate                | Location                                                            |
| -------------------- | ------------------------------------------------------------------- |
| Parser               | `tasks/coverage/misc/pass/` or `fail/`; see the crate's `AGENTS.md` |
| Semantic             | `crates/robusta_semantic/tests/integration/`                        |
| Linter               | [Rules and fix fixtures](crates/robusta_linter/AGENTS.md)           |
| Formatter            | [Inline snapshots and fixtures](crates/robusta_formatter/AGENTS.md) |
| CLI                  | `apps/robusta/tests/cli/`                                           |
| Gradle/Maven plugins | [Unit tests and real builds](jvm/AGENTS.md)                         |

## Pull request guidance

Use the [PR writing skill](.agents/skills/pr-writer/SKILL.md) when writing a pull request title or before opening or updating a pull request. It covers title conventions and the required example layout and evidence for behavior fixes and optimizations.

## Notes

- Rapidly evolving project - APIs may change
- Performance is critical for all changes
- Maintain Java language compatibility through Java 27
- Breaking changes need documentation and discussion
- Fixes never raise the source language level

---

For human contributors see `CONTRIBUTING.md`
