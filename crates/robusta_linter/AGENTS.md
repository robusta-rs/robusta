<!-- Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_linter/AGENTS.md -->

# AGENTS.md

## Adding or changing a lint rule

Run commands from the repository root.

- For a new rule, run `just new-rule <name>`. It creates `src/rules/<rule_name>.rs`, registers the rule in `src/rules.rs`, and runs `cargo lintgen`. Replace each `FIXME` and `TODO` in the new file.
- For an existing rule, edit its module under `src/rules/` directly. Follow the pattern used by nearby rules.
- Start `Rule::run` with a match on `node.kind()` that returns for every other node, so `cargo lintgen` can read the node types it runs on.
- Add tests to the rule's own module with `Tester`. See [uppercase_long_suffix.rs](src/rules/uppercase_long_suffix.rs) and run its tests with `cargo test -p robusta_linter --lib rules::uppercase_long_suffix`. A fixable rule also needs a fixture in `tasks/conformance/fixtures/`.

## Rule code generation

- After adding or modifying a rule, or changing the generator in `tasks/linter_codegen/`, run `cargo lintgen` from the repository root to regenerate the rule enum and the node types each rule runs on.
