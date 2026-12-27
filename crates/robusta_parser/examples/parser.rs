// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_parser/examples/parser.rs
#![expect(clippy::print_stdout)]
//! # Parser Example
//!
//! This example demonstrates how to use the Robusta parser to parse Java files.
//!
//! ## Usage
//!
//! Create a `Test.java` file and run:
//! ```bash
//! cargo run -p robusta_parser --example parser [filename] [--ast] [--comments]
//! ```
//!
//! ## Options
//!
//! - `--ast`: Display the parsed AST structure
//! - `--comments`: Display extracted comments

use pico_args::Arguments;
use robusta_allocator::Allocator;
use robusta_parser::Source;

/// Parse and display information about a Java file
fn main() -> Result<(), String> {
    let mut args = Arguments::from_env();

    // Parse command line arguments
    let show_ast = args.contains("--ast");
    let show_comments = args.contains("--comments");
    let name = args.free_from_str().unwrap_or_else(|_| "Test.java".to_string());

    // Read source file
    let allocator = Allocator::default();
    let source =
        Source::read_from_file(&name, &allocator).map_err(|_| format!("Missing '{name}'"))?;

    // Parse the source code
    let ret = source.parse();
    let unit = ret.unit;
    let source_text = unit.source_text;

    // Display comments if requested
    if show_comments {
        println!("Comments:");
        for comment in &unit.comments {
            let s = comment.content_span(source_text).source_text(source_text);
            println!("{s}");
        }
    }

    // Display AST if requested
    if show_ast {
        println!("AST:");
        println!("{unit:#?}");
    }

    // Report parsing results
    if ret.diagnostics.is_empty() {
        println!("Parsed Successfully.");
    } else {
        for error in ret.diagnostics {
            println!("{}", error.render_with_source_code(source_text));
        }
        println!("Parsed with Errors.");
    }

    Ok(())
}
