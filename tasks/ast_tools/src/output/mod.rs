// Directory adapted from https://github.com/oxc-project/oxc/tree/9c2aca202632ade8ef1a20031aa9a011170a3651/tasks/ast_tools/src/output

use std::{fs, io, path::Path};

use cow_utils::CowUtils;
use proc_macro2::TokenStream;
use robusta_tasks_common::rust_fmt;

mod rust;
mod yaml;

pub use rust::print_rust;

/// Get path for an output.
#[must_use]
pub fn output_path(krate: &str, path: &str) -> String {
    format!("{krate}/src/generated/{path}")
}

/// Add a generated file warning to top of file.
fn add_header(code: &str, generator_path: &str, comment_start: &str) -> String {
    let generator_path = generator_path.cow_replace('\\', "/");
    format!(
        "{comment_start} Auto-generated code, DO NOT EDIT DIRECTLY!\n\
        {comment_start} To edit this generated file you have to edit `{generator_path}`.\n\n\
        {code}"
    )
}

/// An output from codegen: Rust source yet to be printed and formatted.
pub struct Output {
    pub path: String,
    pub tokens: TokenStream,
}

impl Output {
    /// Convert [`Output`] to [`RawOutput`], which prints and formats the output.
    ///
    /// # Errors
    ///
    /// Returns an error if the output does not parse or cannot be formatted.
    pub fn into_raw(self, generator_path: &str) -> io::Result<RawOutput> {
        let content = print_rust(&self.tokens, generator_path)?;
        Ok(RawOutput { path: self.path, content })
    }
}

/// A raw output from codegen: formatted, ready to write to file.
pub struct RawOutput {
    pub path: String,
    pub content: String,
}

impl RawOutput {
    /// Create a [`RawOutput`] from a whole Rust source file, which has no header.
    ///
    /// # Errors
    ///
    /// Returns an error if the source cannot be formatted.
    pub fn from_rust_string(path: String, code: &str) -> io::Result<Self> {
        Ok(Self { path, content: rust_fmt(code)? })
    }

    /// Write [`RawOutput`] to file under `root_path`.
    ///
    /// If contents haven't changed, the file isn't touched, so it does not trigger a rebuild.
    ///
    /// # Errors
    ///
    /// Returns an error if the file or its directory cannot be written.
    pub fn write_to_file(&self, root_path: &Path) -> io::Result<()> {
        let path = root_path.join(&self.path);
        if fs::read_to_string(&path).is_ok_and(|existing| existing == self.content) {
            return Ok(());
        }
        if let Some(parent_path) = path.parent() {
            fs::create_dir_all(parent_path)?;
        }
        fs::write(path, &self.content)
    }
}
