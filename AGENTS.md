<!-- Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/AGENTS.md -->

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
- `robusta_config` - Configuration discovery and file selection
- `robusta_diagnostics` - Error reporting
- `robusta_syntax` - Operators, semantic index types, and symbol and reference kinds
- `robusta_span` - Source spans
- `robusta_str` - Identifier string type with a precomputed hash
- `robusta_allocator` - Memory management
- `robusta_data_structures` - Shared low-level data structures

## Development Commands

Prerequisites: Rust (MSRV: 1.98), JDK 17, CMake and a C/C++ toolchain, just, cargo-binstall

**Setup Notes:**

- `just init` installs `watchexec`, `cargo-insta`, and `cargo-shear`
- Use Conventional Commits for commit messages, like `fix(parser): recover after a malformed member`
- Choose verification from the changed code; reserve `just ready` for an optional broad checkpoint as described below

### Essential Commands

```bash
just fmt             # Format code (run after modifications)
just test            # Run unit/integration tests
just conformance     # Run coverage tests (alias: cargo coverage)
just ready           # Optional broad checkpoint (see below)
cargo lintgen        # Update the lint rule registry and node filters (robusta_linter rule changes)
just ast             # Update generated files (robusta_ast changes)
just config-schema   # Update robusta.schema.json (config or rule changes)
just jvmgen          # Update the JVM policy (robusta_config traversal or CLI option changes)
just allocs          # Update allocation snapshots (parser, semantic, or formatter changes)

# JVM plugins (not part of just ready)
just gradle-test     # Build the native executable and test fake, then run the Gradle plugin suites
just maven-test      # Build the native executable and test fake, then run the Maven plugin suites

# Useful shortcuts
just watch "command" # Watch files and re-run command
just example tool    # Run tool example (e.g., just example parser)
```

More commands can be found in `justfile`.

### Local and stacked development

Before selecting verification checks, read the [verification guidance](.agents/verification.md).

- Select checks from the changed code and its consumers; for a stack, use each PR's diff against its parent.
- Reuse passing results while tested inputs stay unchanged, and keep `just ready` for stable checkpoints that need broad validation.
- Keep the required subsystem checks and per-PR CI; a passing stack tip does not show that the PRs below it pass.

## Manual Testing & Examples

Run the CLI through stdin for quick testing and debugging:

```bash
printf 'class A{long n=10l;}\n' |
  cargo run --locked --bin robusta -- format --fix --stdin-filepath Example.java
cargo run --locked --bin robusta -- lint --rules
```

## Code Navigation

### Key Locations

- AST: Start with `robusta_ast`, use `robusta_ast_visit` for traversal
- Linting rules: `crates/robusta_linter/src/rules/`
- Parser: `crates/robusta_parser/src/lib.rs`, grammar in `src/java/`, lexer in `robusta_lexer`
- CLI: arguments in `apps/robusta/src/command/`, dispatch in `apps/robusta/src/run.rs`
- Tests: Co-located with source, integration in `tests/`, uses `insta` for snapshots

### Conventions

- Use `robusta_allocator` for memory management
- Follow rustfmt config in `.rustfmt.toml`
- Use `robusta_diagnostics` for errors with source locations
- Performance-critical: avoid unnecessary allocations

## Common Tasks

### Parser Changes

1. Research and test grammar changes against the Java Language Specification
2. Update AST definitions in `robusta_ast` if needed, then run `just ast`
3. Ensure existing tests pass
4. Add parser tests, and formatter tests for every new printable AST shape

## Testing

Use the affected area's existing test harness for regressions and new features. Add cases or fixtures to it instead of adding standalone unit tests or new test infrastructure. Follow the guidance below and any guide the area's row names under [Where to Add Tests](#where-to-add-tests).

Robusta uses several testing approaches:

- **Unit/Integration tests**: Standard Rust tests, inline and in `tests/` directories
- **Coverage tests**: Parser and formatter checks over misc fixtures and Java corpora
- **Conformance tests**: Built-in fixes compiled with `javac` across Java releases
- **Snapshot tests**: Track expected outputs using `insta`

### Quick Test Commands

```bash
just test                        # Run all Rust tests
cargo test -p <crate_name>       # Test specific crate
just conformance                 # Run coverage tests (alias: cargo coverage)
cargo coverage parser            # Parser coverage only
cargo coverage /path/to/corpus   # Also check every .java file under a directory
cargo conformance                # Compile fix output across Java releases (JDK 25+)
```

### Coverage Testing

The coverage task in `tasks/coverage` parses and formats the `misc` fixtures in `tasks/coverage/misc/`, then every corpus directory given on the command line. It checks that each `pass` fixture and corpus file parses, each `fail` fixture is rejected, and formatting keeps every significant token and comment and is stable on a second pass. See [`tasks/coverage/README.md`](tasks/coverage/README.md) for selecting a tool, passing corpus roots, and `--filter`.

Run it with `cargo coverage` or `just conformance`. `cargo conformance` is a separate check that compiles fix output in `tasks/conformance`.

### Snapshot Testing

- Uses `insta` for inline and file snapshots
- Review and accept them as the [snapshot skill](.agents/skills/insta-snapshots/SKILL.md) describes
- An unfiltered `cargo coverage` rewrites its reports in `tasks/coverage/snapshots/`, and formatter fixtures compare with their paired `.expected.java` files; `cargo insta` neither lists nor accepts that output

### JVM Plugin Testing

The Gradle and Maven plugins are tested through the Gradle build in `jvm/`:

```bash
just gradle-test   # Gradle plugin unit, functional, and validation suites
just maven-test    # Maven plugin unit and functional suites
```

- Production sources compile with `--release 8`; tests compile against JDK 17
- The Gradle plugin is tested on Java 8, 11, 17, 21, and 25; CI runs this on Ubuntu 24.04, the newest image that has Java 8
- Unit tests are in `src/test`, Gradle TestKit and Maven Wrapper builds in `src/functionalTest`
- The human diagnostic format is asserted by both the CLI integration snapshots and the Gradle functional suite

### Where to Add Tests

| Crate                | Location                                                                                |
| -------------------- | --------------------------------------------------------------------------------------- |
| Parser               | `tasks/coverage/misc/pass/` or `fail/`; see the crate's `AGENTS.md`                     |
| Semantic             | `crates/robusta_semantic/tests/integration/`                                            |
| Linter               | Inline in rule files; fix fixtures in `tasks/conformance/`; see the crate's `AGENTS.md` |
| Formatter            | Inline snapshots, or `tests/fixtures/java/`; see the crate's `AGENTS.md`                |
| CLI                  | `apps/robusta/tests/cli/`                                                               |
| Gradle/Maven plugins | `src/test` and `src/functionalTest`                                                     |

## Notes

- Rapidly evolving project - APIs may change
- Performance is critical for all changes
- Maintain Java language compatibility through Java 27
- Breaking changes need documentation and discussion
- Fixes never raise the source language level

---

For human contributors see `CONTRIBUTING.md`
