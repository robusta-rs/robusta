mod builder;
mod html;
mod mentions;
mod parser;
mod structure;

pub use builder::{JavadocBuilder, Javadocs, declaration_start};
pub use html::{
    HtmlBlock, block_tag_at, opens_element, preformatted_end, split_tag_name, starts_preformatted,
};
pub use parser::{
    Javadoc, JavadocKind, JavadocParts, Tag, TagForm, columns, description_start, markdown_margin,
    next_column, parse_javadoc, tag_name_character, type_parameter_tag_len,
};
pub use structure::{
    Structure, balanced_inline_end, merge_ranges, opening_fence, starts_with_escape,
};
