#!/usr/bin/env -S just --justfile
# Adapted from https://github.com/oxc-project/oxc/blob/030136bb4907d5bcd39b84e64caf0bc5d1098b66/justfile

set windows-shell := ["powershell.exe", "-NoLogo", "-Command"]
set shell := ["bash", "-cu"]

_default:
  @just --list -u

# ==================== ALIASES ====================
alias r := ready
alias c := conformance
alias f := fix

# ==================== SETUP & INITIALIZATION ====================

# Initialize the project by installing all necessary tools
init:
  cargo binstall watchexec-cli cargo-insta cargo-shear@1.13.1 -y

# Install git pre-commit hook to format files
install-hook:
  echo -e "#!/bin/sh\njust fmt" > .git/hooks/pre-commit
  chmod +x .git/hooks/pre-commit

# ==================== CORE DEVELOPMENT ====================

# When ready, run the same CI commands
ready:
  git diff --exit-code --quiet
  cargo lintgen
  just fmt
  just check
  just test
  just lint
  just doc
  just ast
  git status

# Run cargo check
check *args:
  cargo ck {{args}}

# Run all the tests
test *args:
  cargo test --all-features {{args}}

# Lint the whole project
[unix]
lint *args:
  CARGO_BUILD_WARNINGS=deny cargo lint {{args}}

[windows]
lint *args:
  $Env:CARGO_BUILD_WARNINGS='deny'; cargo lint {{args}}

# Format all files
fmt:
  -cargo shear --fix --check-test-targets # remove all unused dependencies
  cargo fmt
  just fmt-java

# Format the JVM build's Java sources with released Robusta
[unix]
fmt-java:
  ./jvm/gradlew -p jvm :robustaFormatFix

[windows]
fmt-java:
  .\jvm\gradlew.bat -p jvm :robustaFormatFix

[unix]
doc *args:
  RUSTDOCFLAGS='-D warnings' cargo doc --no-deps --document-private-items --all-features {{args}}

[windows]
doc *args:
  $Env:RUSTDOCFLAGS='-D warnings'; cargo doc --no-deps --document-private-items --all-features {{args}}

# Fix all auto-fixable format and lint issues
fix:
  cargo clippy --fix --allow-staged --no-deps
  just fmt
  git status

# ==================== DEVELOPMENT TOOLS ====================

watch *args='':
  watchexec --no-vcs-ignore {{args}}

watch-check:
  just watch "'cargo check; cargo clippy'"

watch-example *args='':
  just watch 'just example {{args}}'

# Run examples in parser
example tool *args='':
  cargo run -p robusta_{{tool}} --example {{tool}} -- {{args}}

# Run the benchmarks
benchmark:
  cargo benchmark

# Run benchmarks for a single component
benchmark-one *args:
  cargo benchmark --bench {{args}}

# Update memory allocation snapshots
allocs:
  cargo allocs

# ==================== TESTING & CONFORMANCE ====================

# Run all conformance tests
coverage:
  cargo coverage
  cargo conformance

# Run the misc fixtures and any Java corpora given
conformance *args='':
  cargo coverage {{args}}

# ==================== AST & CODEGEN ====================

# Generate AST related boilerplate code.
ast:
  cargo run -p robusta_ast_tools

# ==================== PARSER ====================

# Parser-specific commands will be added here as needed

# ==================== LINTER & FORMATTER ====================

# robusta release build
robusta:
  cargo build -p robusta_cli --release

# watch robusta, e.g. `just watch-robusta lint Test.java`
watch-robusta *args='':
  just watch 'cargo run -p robusta_cli -- {{args}}'

# Create a new lint rule
new-rule name:
  cargo run -p rulegen {{name}}
  just config-schema
  just fmt

# ==================== PLAYGROUND ====================

# Install wasm32-wasip1-threads for playground
install-wasm:
  rustup target add wasm32-wasip1-threads

build-playground:
  pnpm --filter robusta-playground build

# Watches only the sources, because the build writes beside them
watch-playground:
  just watch --watch crates --watch napi/playground/src 'pnpm --filter robusta-playground build-dev'

# ==================== UTILITIES & ADVANCED ====================

# Generate website documentation, intended for updating the robusta.rs website.
# Path should be the path to your clone of https://github.com/robusta-rs/website
# When testing changes to the website documentation, you may also want to run `pnpm run fmt`
# in the website directory.
website path:
  cargo run -p website_linter rules --rules-json {{path}}/.vitepress/data/rules.json --rule-docs {{path}}/src/docs/guide/usage/linter/rules --git-ref $(git rev-parse HEAD) --rule-count {{path}}/src/docs/guide/usage
  cargo run -p website_linter cli > {{path}}/src/docs/guide/usage/generated-cli.md
  cargo run -p website_linter schema-markdown > {{path}}/src/docs/guide/usage/generated-config.md

# Generate configuration schema json for `robusta.schema.json`
config-schema:
  cargo run -p website_linter schema-json

# Automatically DRY up Cargo.toml manifests in a workspace
autoinherit:
  cargo binstall cargo-autoinherit
  cargo autoinherit

# ==================== GRADLE AND MAVEN PLUGINS ====================

# Regenerate the JVM policy from the native CLI and configuration.
jvmgen:
  cargo run -p robusta_jvm_codegen

# Build the debug native executable and the fake the plugin tests run.
plugin-binaries:
  cargo build --bin robusta --bin robusta_plugin_fake

# Run the Gradle plugin unit, functional, and validation suites.
gradle-test: plugin-binaries
  #!/usr/bin/env bash
  set -euo pipefail
  cd {{justfile_directory()}}/jvm
  ./gradlew :common:test :gradle-plugin:test :gradle-plugin:functionalTest \
    :gradle-plugin:validatePlugins \
    "-ProbustaFakeExecutable={{justfile_directory()}}/target/debug/robusta_plugin_fake" \
    "-ProbustaDebugExecutable={{justfile_directory()}}/target/debug/robusta"

# Run the Maven plugin unit and Maven-Wrapper-driven functional suites.
maven-test: plugin-binaries
  #!/usr/bin/env bash
  set -euo pipefail
  cd {{justfile_directory()}}/jvm
  ./gradlew :common:test :maven-plugin:test :maven-plugin:functionalTest \
    "-ProbustaFakeExecutable={{justfile_directory()}}/target/debug/robusta_plugin_fake" \
    "-ProbustaDebugExecutable={{justfile_directory()}}/target/debug/robusta"
