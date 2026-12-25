# AGENTS.md

## Adding Linting Rule

1. Add `crates/robusta_linter/src/rules/<rule_name>.rs` with a `<rule_name>_diagnostic` function and `declare_robusta_lint!`
2. Implement `Rule::run`, starting with a match on `node.kind()` that returns for every other node, so `cargo lintgen` can read the node types it runs on
3. Add tests in same module with `Tester`
4. Add a `mod` statement to `rules.rs` and run `cargo lintgen`; a fixable rule also needs a fixture in `tasks/conformance/fixtures/`
