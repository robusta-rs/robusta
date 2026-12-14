use robusta_syntax::unicode_escape::SourceBytes;

use crate::ast::*;

impl StringLiteral<'_> {
    /// Whether this is written as a text block (JLS §3.10.6).
    pub fn is_text_block(&self) -> bool {
        Self::spells_text_block(self.raw)
    }

    /// Whether the string literal spelled `raw` is a text block: it opens with
    /// three quotes, any of which a Unicode escape can spell (JLS §3.3).
    pub fn spells_text_block(raw: &str) -> bool {
        let mut bytes = SourceBytes::new(raw);
        (0..3).all(|_| {
            bytes.next_with_escapes(|byte| byte == b'"').is_some_and(|(byte, _)| byte == b'"')
        })
    }
}
