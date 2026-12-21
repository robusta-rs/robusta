use std::io;

mod test_file;

pub use crate::test_file::*;

/// The I/O error for a failed directory walk. walkdir's message names the path
/// but leaves the operating system's reason to its source, so the reason is
/// appended.
pub fn walk_error(error: &walkdir::Error) -> io::Error {
    let message =
        error.io_error().map_or_else(|| error.to_string(), |cause| format!("{error}: {cause}"));
    io::Error::other(message)
}
