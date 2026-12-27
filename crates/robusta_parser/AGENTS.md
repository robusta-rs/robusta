<!-- Adapted from https://github.com/oxc-project/oxc/blob/95e947e85dee8def50648c3328eb4680d8ebdc16/crates/oxc_parser/AGENTS.md -->

# Coding agent guides for `crates/robusta_parser`

## Testing parser behavior

Check grammar changes against the Java Language Specification. Update `robusta_ast` if needed, then run `just ast`. Cover new syntax and diagnostic regressions with coverage fixtures, and every new printable AST shape with a [formatter test](../robusta_formatter/AGENTS.md#verification) too.

Before adding a `misc` fixture, check whether the case is already covered by an existing fixture.

Use:

```text
tasks/coverage/misc/pass/
tasks/coverage/misc/fail/
```

Put valid syntax that must parse successfully in `pass/`, and invalid syntax or diagnostic regressions in `fail/`.

If the regression fixes a Robusta GitHub issue, name the fixture after the issue. Otherwise, choose a short descriptive name for the syntax or diagnostic category:

```text
tasks/coverage/misc/pass/robusta-12345.java
tasks/coverage/misc/pass/var-as-identifier.java
tasks/coverage/misc/fail/method-without-body.java
```

From the repository root, run a single fixture. Check that `parser_misc` reports one positive or one negative case passing:

```sh
cargo coverage parser --filter misc/pass/var-as-identifier.java
cargo coverage parser --filter misc/fail/method-without-body.java
```

For parser changes, run full parser coverage and check the allocation snapshots:

```sh
cargo coverage parser
just allocs
```

## When to use crate tests

Do not add parser or lexer unit tests unless the user explicitly requests them. Reserve those tests for parser API behavior, lexer internals, or implementation details that cannot be represented as a source fixture, such as node IDs or the tree kept after recovery.
