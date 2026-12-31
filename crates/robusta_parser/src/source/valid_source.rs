//! [`ValidSource`] - source text which has been validated, and so can be parsed.

use robusta_allocator::Allocator;
use robusta_lexer::MAX_LEN;
use robusta_span::Span;

use crate::diagnostics::{self, ParserDiagnostic};

use super::Source;

/// Source text which has been validated, and so can be parsed.
///
/// Its source text is:
///
/// - Valid UTF-8.
/// - No longer than [`MAX_LEN`].
///
/// `Parser::new` takes a `ValidSource`, so a `Parser` cannot be created for source text
/// which has not been validated.
///
/// The length limit keeps offsets into the source text within the `u32` fields of a
/// [`Span`].
pub struct ValidSource<'a> {
    source_text: &'a str,
    /// Allocator which source text is stored in, and to allocate the AST in.
    allocator: &'a Allocator,
}

impl<'a> ValidSource<'a> {
    /// Validate a [`Source`], and convert it to a [`ValidSource`].
    ///
    /// # Errors
    ///
    /// Returns the [`ParserDiagnostic`] to report, if source is longer than [`MAX_LEN`],
    /// or is not valid UTF-8.
    pub fn new(mut source: Source<'a>) -> Result<Self, ParserDiagnostic<'a>> {
        // Check length first, to avoid checking a very long source is valid UTF-8 for no reason
        if source.len > MAX_LEN {
            return Err(diagnostics::overlong_source(Span::empty(0)));
        }

        let Ok(source_text) = source.as_str() else {
            return Err(diagnostics::file_appears_to_be_binary(Span::empty(0)));
        };
        Ok(Self { source_text, allocator: source.allocator })
    }

    /// Get source text.
    #[inline]
    pub fn source_text(&self) -> &'a str {
        self.source_text
    }

    /// Get [`Allocator`] to allocate the AST in.
    #[inline]
    pub fn allocator(&self) -> &'a Allocator {
        self.allocator
    }
}
