<!-- Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_semantic/AGENTS.md -->

# Coding agent guides for `crates/robusta_semantic`

## Testing semantic behavior

Run `cargo test -p robusta_semantic` from the repository root for the full crate suite. Use the focused commands below while debugging.

Before adding a test, check whether the case is already covered by an existing one. `cargo coverage` runs no semantic analysis, so its [fixtures](../robusta_parser/AGENTS.md) do not cover semantic behavior.

## Integration tests

Use `crates/robusta_semantic/tests/integration/` for scope, symbol, binding, reference, and node regressions, and for the errors semantic analysis reports. The tests assert through the Rust API, except those of the control-flow graph.

Add the case to the module for its area, such as `scopes.rs`, `symbols.rs`, or `pattern_variables.rs`. Where a test there already checks the same rule over a list of sources, extend its list.

Build the source with the helpers in [`util.rs`](tests/integration/util.rs): `build` for source that must analyze without diagnostics, and `build_with_errors` to assert on the diagnostics.

The control-flow graph of each file in [`cfg_fixtures/`](tests/integration/cfg_fixtures) is a snapshot. To cover more of it, add a file there or extend one, and read the new snapshot.

Run integration tests with:

```sh
cargo test -p robusta_semantic --test integration
# Run a subset by module path
cargo test -p robusta_semantic --test integration scopes::
```
