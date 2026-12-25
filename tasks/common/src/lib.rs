// Directory adapted from https://github.com/oxc-project/oxc/tree/9c2aca202632ade8ef1a20031aa9a011170a3651/tasks/common/src

use std::{
    io,
    path::{Path, PathBuf},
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

/// The I/O error for a failed directory walk. walkdir's message names the path
/// but leaves the operating system's reason to its source, so the reason is
/// appended.
pub fn walk_error(error: &walkdir::Error) -> io::Error {
    let message =
        error.io_error().map_or_else(|| error.to_string(), |cause| format!("{error}: {cause}"));
    io::Error::other(message)
}
