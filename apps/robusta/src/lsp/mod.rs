// Directory adapted from https://github.com/oxc-project/oxc/tree/36f13e868abfde5d6281e71a31409e9b8ac1e36c/apps/oxlint/src/lsp

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use robusta_language_server::{WorkerManager, run_server, uri_utils::split_authority_and_path};
use tokio::runtime::Runtime;
use tower_lsp_server::gen_lsp_types::Uri;

use crate::result::CliRunResult;
use server_tool::ServerToolBuilder;

mod code_actions;
mod commands;
mod error_with_position;
mod options;
mod server_formatter;
mod server_linter;
mod server_tool;
#[cfg(test)]
mod tester;

// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/apps/oxfmt/src/lsp/mod.rs
/// The path of an in-memory document,
/// so that `ignore-patterns` and `overrides` see it as a Java file.
fn create_fake_file_path(root: &Path, uri: &Uri) -> PathBuf {
    let (authority, path) = split_authority_and_path(uri).unwrap_or_default();
    // Use the authority (if available) or the last segment of the path as the file name, defaulting to "Untitled" if neither is available
    let mut name = if authority.is_empty() {
        path.rsplit_once('/').map_or("Untitled", |(_, segment)| segment)
    } else {
        authority
    };
    // if the last character is `/`, the name will be empty, so we need to check for that as well
    if name.is_empty() {
        name = "Untitled";
    }
    root.join(format!("{name}.java"))
}

/// Run the language server until its client disconnects.
///
/// The language server is the only path that needs an async runtime, so the
/// Tokio runtime is created here, not for every command.
pub fn run_lsp() -> CliRunResult {
    init_tracing();
    let runtime = Runtime::new().expect("Failed to build the Tokio runtime for the LSP");
    let server = run_server(
        "robusta".to_string(),
        env!("CARGO_PKG_VERSION").to_string(),
        WorkerManager::new(Arc::new(ServerToolBuilder)),
    );
    // On a worker thread, whose stack is as large as that of `lint`'s threads on every platform.
    runtime.block_on(runtime.spawn(server)).expect("the language server does not panic");
    CliRunResult::LanguageServerExited
}

/// Log to standard error what `ROBUSTA_LOG` selects, such as
/// `ROBUSTA_LOG=robusta_language_server=debug`.
// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/apps/oxlint/src/init.rs
fn init_tracing() {
    use tracing_subscriber::{filter::Targets, prelude::*};

    // Usage without the `regex` feature.
    // <https://github.com/tokio-rs/tracing/issues/1436#issuecomment-918528013>
    let targets = std::env::var("ROBUSTA_LOG")
        .ok()
        .and_then(|targets| targets.parse::<Targets>().ok())
        .unwrap_or_default();
    tracing_subscriber::registry()
        .with(targets)
        .with(
            tracing_subscriber::fmt::layer()
                // https://github.com/tokio-rs/tracing/issues/2492
                .with_writer(std::io::stderr),
        )
        .init();
}

#[cfg(test)]
mod test {
    use std::path::Path;

    use tower_lsp_server::gen_lsp_types::Uri;

    use super::create_fake_file_path;

    #[test]
    fn test_create_fake_file_path() {
        let root = Path::new("root");
        for (uri, name) in [
            ("untitled:Untitled-1", "Untitled.java"),
            ("untitled://Untitled-1", "Untitled-1.java"),
            ("vscode-userdata:/c%3A/Users/User/Example", "Example.java"),
            ("untitled:/directory/", "Untitled.java"),
        ] {
            assert_eq!(create_fake_file_path(root, &Uri::from(uri)), root.join(name), "{uri}");
        }
    }
}
