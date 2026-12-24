// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/tasks/ast_tools/src/output/yaml.rs

use std::fmt::Write;

use crate::AST_CHANGES_WATCH_LIST_PATH;

use super::{RawOutput, add_header};

/// Add header to YAML.
fn print_yaml(code: &str, generator_path: &str) -> String {
    add_header(code, generator_path, "#")
}

impl RawOutput {
    /// Generate CI watch list YAML file.
    ///
    /// This is used in `ast_changes` CI job to skip running `robusta_ast_tools`
    /// unless relevant files have changed.
    ///
    /// The watch list includes:
    /// * Glob patterns for watched crates (`{crate}/src/**/*.rs`)
    /// * Generated output file paths (excluding those already covered by crate globs)
    /// * `ast_tools` crate itself, and the task helpers it uses
    /// * CI workflow file
    /// * Config files (`Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.rustfmt.toml`)
    ///
    /// `crate_paths` are crates containing AST types (discovered via `cargo metadata`).
    #[must_use]
    pub fn yaml_watch_list(outputs: &[Self], mut crate_paths: Vec<String>) -> Self {
        // Add trailing slashes to crate paths, so can use them for prefix matching below
        for path in &mut crate_paths {
            path.push('/');
        }

        // Convert crate paths to glob patterns
        let crate_globs =
            crate_paths.iter().map(|path| format!("{path}src/**/*.rs")).collect::<Vec<_>>();

        // Collect output paths, excluding those already covered by crate globs
        let output_paths = outputs.iter().map(|output| output.path.as_str()).filter(|path| {
            !crate_paths
                .iter()
                .find_map(|crate_path| path.strip_prefix(crate_path.as_str()))
                .is_some_and(|rest| rest.starts_with("src/"))
        });

        // Combine all paths
        let mut paths = [
            AST_CHANGES_WATCH_LIST_PATH,
            "tasks/ast_tools/src/**",
            "tasks/common/src/**",
            ".github/workflows/ci.yml",
            ".rustfmt.toml",
            "rust-toolchain.toml",
            "Cargo.toml",
            "Cargo.lock",
        ]
        .into_iter()
        .chain(crate_globs.iter().map(String::as_str))
        .chain(output_paths)
        .collect::<Vec<_>>();

        paths.sort_unstable();

        // Generate YAML
        let mut code = "src:\n".to_string();
        for path in paths {
            writeln!(code, "  - '{path}'").unwrap();
        }

        Self { path: AST_CHANGES_WATCH_LIST_PATH.to_string(), content: print_yaml(&code, file!()) }
    }
}
