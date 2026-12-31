<!-- Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/napi/AGENTS.md -->

# Gradle and Maven plugins

Add plugin regressions to the affected plugin's `src/test`, or to its `src/functionalTest` when they need a real build, which runs through Gradle TestKit or the Maven Wrapper. Code both plugins share has its tests in `common/src/test`.

Run from the repository root:

```sh
just gradle-test
just maven-test
```

Both rebuild the native executable first, so the tests exercise the updated Rust code. `just ready` runs neither.

Production sources compile with `--release 8`, and tests with Java 17. Both commands leave out two tasks of each plugin, which run in [CI](../.github/workflows/ci.yml): `compatibilityTest` runs it on the oldest supported Gradle or Maven and the newest release of each major version, and `jvmCompatibilityTest` on Java 8, 11, 17, 21 and 25.

The CLI's snapshots and the Gradle functional tests both assert the format of printed diagnostics. Update both when it changes.
