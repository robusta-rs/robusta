<!-- Adapted from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/tasks/benchmark/README.md -->

# Benchmark

## Locally

```sh
# On PR branch
cargo bench -p robusta_benchmark --bench parser -- --save-baseline pr
git checkout main
cargo bench -p robusta_benchmark --bench parser -- --save-baseline main
critcmp # via `cargo binstall critcmp`
```
