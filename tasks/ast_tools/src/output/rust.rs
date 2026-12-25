// Adapted from https://github.com/oxc-project/oxc/blob/566b11b2db6b664e787e67e2199d4ffcaa31c30a/tasks/ast_tools/src/output/rust.rs

use std::io;

use lazy_regex::{Captures, Lazy, Regex, lazy_regex, regex::Replacer};
use proc_macro2::TokenStream;
use robusta_tasks_common::rust_fmt;

use crate::invalid;

use super::add_header;

/// Format Rust code, and add header.
///
/// # Errors
///
/// Returns an error if `tokens` do not parse or `rustfmt` fails.
pub fn print_rust(tokens: &TokenStream, generator_path: &str) -> io::Result<String> {
    // Note: Cloning `TokenStream` is cheap, because internally it's an `Rc`
    let file = syn::parse2(tokens.clone())
        .map_err(|error| invalid(format!("generated code does not parse: {error}\n{tokens}")))?;
    let code = prettyplease::unparse(&file);
    let code = COMMENT_REGEX.replace_all(&code, CommentReplacer).to_string();
    rust_fmt(&add_header(&code, generator_path, "//"))
}

/// Replace doc comments which start with `@` with plain comments or line breaks.
///
/// Original comment can be either `///@` or `//!@`.
///
/// * `///@ foo` becomes `// foo`.
/// * `//!@ foo` becomes `// foo`.
/// * `///@@line_break` is removed - i.e. line break.
/// * `//!@@line_break` is removed - i.e. line break.
///
/// `quote!` macro ignores plain comments, but we can use these to generate plain comments
/// in generated code.
///
/// `//!@` form can be used to insert a line break in a position where `///@ ...`
/// is not valid syntax e.g. before an `#![expect(...)]`.
///
/// To dynamically generate a comment, use `format!("@ NOTE: {} doesn't exist!", name)`
/// as the value of an outer `#[doc = ...]` or inner `#![doc = ...]` attribute.
struct CommentReplacer;

impl Replacer for CommentReplacer {
    fn replace_append(&mut self, caps: &Captures, dst: &mut String) {
        assert_eq!(caps.len(), 2);
        let body = caps.get(1).unwrap().as_str();
        if body != "@line_break" {
            dst.push_str("//");
            dst.push_str(body);
        }
    }
}

static COMMENT_REGEX: Lazy<Regex> = lazy_regex!(r"[ \t]*//[/!]@(.*)");

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::print_rust;

    #[test]
    fn comment_markers_become_comments_and_line_breaks() {
        let tokens = quote! {
            //!@ Inner comment
            //!@@line_break
            #![allow(dead_code)]
            ///@ Outer comment
            ///@@line_break
            fn generated() {}
        };
        let output = print_rust(&tokens, "generator.rs").expect("generated code should format");
        assert_eq!(
            output,
            "// Auto-generated code, DO NOT EDIT DIRECTLY!\n\
             // To edit this generated file you have to edit `generator.rs`.\n\n\
             // Inner comment\n\n\
             #![allow(dead_code)]\n\
             // Outer comment\n\n\
             fn generated() {}\n"
        );
    }

    #[test]
    fn malformed_code_is_an_error() {
        let error =
            print_rust(&quote!(fn broken), "generator.rs").expect_err("tokens should not parse");
        assert!(error.to_string().contains("does not parse"), "{error}");
        assert!(error.to_string().ends_with("fn broken"), "{error}");
    }
}
