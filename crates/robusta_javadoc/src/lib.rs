mod builder;
mod html;
pub mod markdown;
mod parser;
mod structure;

pub use builder::{JavadocFinder, Javadocs, declaration_start};
pub use html::{HtmlBlock, block_tag_at};
pub use parser::{Javadoc, JavadocKind, JavadocParts, Tag, TagForm, parse_javadoc};
pub use structure::{
    Block, Flow, FlowKind, Structure, balanced_inline_end, has_to_start_line, markdown_reflow_start,
};
