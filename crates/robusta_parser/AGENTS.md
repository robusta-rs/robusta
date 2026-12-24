<!-- Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_parser/AGENTS.md -->

# Coding agent guides for `crates/robusta_parser`

## Testing parser behavior

Parser syntax regressions should usually be tested through coverage fixtures, not Rust unit tests in this crate.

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

Run a focused parser coverage case with:

```sh
cargo coverage parser --filter misc/pass/var-as-identifier.java
cargo coverage parser --filter misc/fail/method-without-body.java
```

Run all parser coverage with:

```sh
cargo coverage parser
```

## When to use crate tests

Use Rust tests in `crates/robusta_parser` only for parser API behavior or focused implementation details that cannot be represented as a source fixture, such as node IDs or the tree kept after recovery.

Do not add ordinary syntax or diagnostic regressions there when a `tasks/coverage/misc` fixture can cover the behavior.
