<!-- Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/napi/AGENTS.md -->

# Node.js bindings

`robusta-playground` is the binding that the playground runs in the browser. Building it needs pnpm and the Node.js version in [`.node-version`](../.node-version).

Rebuild the binding after changes to its Rust API, and commit the generated files. Run from the repository root:

```sh
just install-wasm
just build-playground
```

`robusta-playground` has no test suite. Check the affected stage in [lib.rs](playground/src/lib.rs) and its [options](playground/src/options.rs).
