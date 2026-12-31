# Coding agent guides for `apps/robusta`

Robusta's command line is one native Rust executable that formats and lints Java.

## Overview

- Entry point: `main()` in `src/main.rs`, which calls `run_cli()` in `src/lib.rs`
- Arguments: `command()` in `src/command/mod.rs`, with the lint and ignore options in files beside it
- Dispatch: `run()` in `src/run.rs`
  - `check`, `format`, and `lint` go to `CliRunner` in `src/lint.rs`, which also handles a document from standard input (`--stdin-filepath`)
  - `init` and `config` go to `src/mode/`
  - `lsp` goes to `src/lsp/`, which formats and lints for the server in `crates/robusta_language_server`
- Build with `cargo build --bin robusta`
