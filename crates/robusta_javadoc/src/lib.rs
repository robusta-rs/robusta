mod builder;
mod html;
mod mentions;
mod parser;

pub use builder::{JavadocBuilder, Javadocs, declaration_start};
pub use html::{
    HtmlBlock, block_tag_at, opens_element, preformatted_end, split_tag_name, starts_preformatted,
};
pub use parser::{
    Javadoc, JavadocKind, JavadocParts, Structure, Tag, TagForm, balanced_inline_end, columns,
    description_start, markdown_margin, merge_ranges, next_column, opening_fence, parse_javadoc,
    starts_with_escape, tag_name_character, type_parameter_tag_len,
};
