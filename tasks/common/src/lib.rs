// Directory adapted from https://github.com/oxc-project/oxc/tree/9c2aca202632ade8ef1a20031aa9a011170a3651/tasks/common/src

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

mod test_file;

pub use crate::test_file::*;

/// # Panics
/// Invalid Project Root
pub fn project_root() -> PathBuf {
    project_root::get_project_root().unwrap()
}

/// Normalizes the path when on Windows to using forward slash delimiters.
#[expect(clippy::disallowed_methods, reason = "the path is returned as an owned string")]
pub fn normalize_path<P: AsRef<Path>>(path: P) -> String {
    path.as_ref().to_string_lossy().replace('\\', "/")
}

// Adapted from https://github.com/oxc-project/oxc/blob/566b11b2db6b664e787e67e2199d4ffcaa31c30a/tasks/ast_tools/src/output/rust.rs
/// Format Rust code with the workspace's pinned `rustfmt` and settings.
///
/// Does not format on disk - interfaces with `rustfmt` via stdin/stdout.
///
/// # Errors
///
/// Returns an error if `rustfmt` is not installed or rejects `source_text`.
///
/// # Panics
///
/// Panics if the piped stdin of `rustfmt` is missing.
pub fn rust_fmt(source_text: &str) -> io::Result<String> {
    // `cargo +<toolchain>` sets `RUSTUP_TOOLCHAIN`, which would override the toolchain file.
    let mut rustfmt = Command::new("rustfmt")
        .args(["--edition", "2024"])
        .env_remove("RUSTUP_TOOLCHAIN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| io::Error::new(error.kind(), format!("failed to run rustfmt: {error}")))?;

    // Report rustfmt's own error before a write it cut short.
    let written = rustfmt.stdin.take().expect("stdin is piped").write_all(source_text.as_bytes());
    let output = rustfmt.wait_with_output()?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(format!("rustfmt failed: {error}")));
    }
    written?;
    String::from_utf8(output.stdout)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// The I/O error for a failed directory walk. walkdir's message names the path
/// but leaves the operating system's reason to its source, so the reason is
/// appended.
pub fn walk_error(error: &walkdir::Error) -> io::Error {
    let message =
        error.io_error().map_or_else(|| error.to_string(), |cause| format!("{error}: {cause}"));
    io::Error::other(message)
}
