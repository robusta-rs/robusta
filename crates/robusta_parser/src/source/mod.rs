// Directory adapted from https://github.com/oxc-project/oxc/tree/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_parser/src/source

//! [`Source`] - holds source to be parsed, stored in an arena with padding after it.

use std::{
    alloc::Layout,
    ptr::NonNull,
    slice,
    str::{self, Utf8Error},
};

use robusta_allocator::Allocator;
use simdutf8::basic;

mod reader;
mod valid_source;
pub use valid_source::ValidSource;

#[cfg(test)]
mod tests;

/// Source to be parsed.
///
/// The source bytes are always stored in the [`Allocator`]'s arena, starting at a multiple of
/// [`ALIGNMENT`] and followed by [`PADDING`] zero bytes.
///
/// # Creating a `Source`
///
/// - [`from_str`] copies a `&str` into the arena.
/// - [`from_strs`] copies several `&str`s into the arena, concatenated together.
/// - [`read_from_file`] reads a file directly into the arena, without copying it again.
/// - [`read_from_reader`] reads from a reader (e.g. stdin) directly into the arena.
///
/// `Source` does not check that the source bytes are valid UTF-8. [`parse`] and [`as_str`] do.
///
/// # Example
///
/// ```
/// use robusta_allocator::Allocator;
/// use robusta_parser::Source;
///
/// let allocator = Allocator::default();
/// let mut source = Source::from_str("class A {}", &allocator);
/// assert_eq!(source.as_str(), Ok("class A {}"));
/// ```
///
/// [`PADDING`]: Self::PADDING
/// [`ALIGNMENT`]: Self::ALIGNMENT
/// [`from_str`]: Self::from_str
/// [`from_strs`]: Self::from_strs
/// [`read_from_file`]: Self::read_from_file
/// [`read_from_reader`]: Self::read_from_reader
/// [`parse`]: Self::parse
/// [`as_str`]: Self::as_str
//
// # Invariants
//
// 1. `ptr` points to a region of memory `len + PADDING` bytes long, within `allocator`'s arena.
// 2. `ptr` is valid for reading all of that region, for the whole of `'a`.
// 3. The first `len` bytes of the region are initialized.
// 4. The `PADDING` bytes after them are zero.
// 5. Nothing writes to the region during `'a`.
// 6. If `is_valid_utf8` is `true`, the first `len` bytes are valid UTF-8.
// 7. `ptr` is aligned on `ALIGNMENT`.
pub struct Source<'a> {
    /// Pointer to start of source bytes.
    ptr: NonNull<u8>,
    /// Length of source in bytes, not including padding.
    len: usize,
    /// `true` if source bytes are known to be valid UTF-8.
    is_valid_utf8: bool,
    /// Allocator which source bytes are stored in.
    allocator: &'a Allocator,
}

impl<'a> Source<'a> {
    /// Number of zero bytes which follow the source bytes.
    pub const PADDING: usize = 64;

    /// Alignment of the start of the source bytes.
    ///
    /// Together with the [`PADDING`](Self::PADDING) after the source bytes, this means the source
    /// can be read in aligned blocks of `ALIGNMENT` bytes.
    pub const ALIGNMENT: usize = 64;

    /// Create a [`Source`] from a `&str`.
    ///
    /// `source_text` is copied into `allocator`.
    ///
    /// # Panics
    ///
    /// Panics if `source_text` is too long to allocate with its padding.
    pub fn from_str(source_text: &str, allocator: &'a Allocator) -> Self {
        Self::from_strs([source_text], allocator)
    }

    /// Create a [`Source`] from an array of `&str`s, concatenated together.
    ///
    /// The strings are copied into `allocator` one after another, to form a single source.
    /// This copies each string once. Concatenating them into a string first,
    /// and passing that to [`from_str`](Self::from_str), would copy them twice.
    ///
    /// # Panics
    ///
    /// Panics if the strings together are too long to allocate with the padding.
    pub fn from_strs<const N: usize>(strs: [&str; N], allocator: &'a Allocator) -> Self {
        let len = strs.iter().try_fold(0usize, |len, s| len.checked_add(s.len()));
        let (len, layout) = len
            .and_then(|len| Some((len, padded_layout(len)?)))
            .expect("source text should fit in an allocation");
        let ptr = allocator.alloc_layout(layout);

        let mut dest_ptr = ptr;
        for s in strs {
            let src_ptr = NonNull::from(s.as_bytes()).cast::<u8>();
            // SAFETY: `ptr` points to a new allocation of `len + PADDING` bytes, and `len` is
            // the total length of the strings. `dest_ptr` is `ptr` plus the lengths of the strings
            // before this one. So `dest_ptr` is valid for writing `s.len()` bytes, and the pointer
            // after them is in bounds of the allocation. A new allocation cannot overlap `s`.
            unsafe {
                dest_ptr.copy_from_nonoverlapping(src_ptr, s.len());
                dest_ptr = dest_ptr.add(s.len());
            }
        }

        // SAFETY:
        // - `ptr` points to a new allocation of `len + PADDING` bytes in `allocator`'s arena,
        //   aligned on `ALIGNMENT`. Nothing else has a pointer or reference to it.
        // - The first `len` bytes were initialized just above.
        // - A concatenation of valid UTF-8 strings is valid UTF-8.
        unsafe { Self::from_raw_parts(ptr, len, true, allocator) }
    }

    /// Create a [`Source`] from source bytes which are already in `allocator`'s arena.
    ///
    /// The source bytes are the `len` bytes starting at `ptr`.
    /// This function writes [`PADDING`](Self::PADDING) zero bytes after them.
    ///
    /// # SAFETY
    ///
    /// - `ptr` must point to a region of memory `len + PADDING` bytes long, within `allocator`'s
    ///   arena, and be aligned on [`ALIGNMENT`](Self::ALIGNMENT).
    /// - `ptr` must be valid for reading and writing all of that region, for the whole of `'a`.
    /// - The first `len` bytes of the region must be initialized.
    /// - No reference to any part of the region may exist, and it must not be written to during
    ///   `'a`, except by this function.
    /// - If `is_valid_utf8` is `true`, the first `len` bytes must be valid UTF-8.
    unsafe fn from_raw_parts(
        ptr: NonNull<u8>,
        len: usize,
        is_valid_utf8: bool,
        allocator: &'a Allocator,
    ) -> Self {
        // SAFETY: Caller guarantees `ptr` is valid for writing `len + PADDING` bytes,
        // and that no reference to the last `PADDING` bytes of them exists
        unsafe { ptr.add(len).write_bytes(0, Self::PADDING) };

        Self { ptr, len, is_valid_utf8, allocator }
    }

    /// Get [`Allocator`] which source bytes are stored in.
    #[inline]
    pub fn allocator(&self) -> &'a Allocator {
        self.allocator
    }

    /// Get source bytes, without padding.
    #[inline]
    fn as_bytes(&self) -> &'a [u8] {
        // SAFETY: `ptr` points to `len` initialized bytes, which are valid for reads for `'a`,
        // and nothing writes to them during `'a`
        unsafe { slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    /// Get source as a `&str`.
    ///
    /// If source is not already known to be valid UTF-8, this validates it,
    /// which is a pass over the whole source.
    /// The result is recorded, so later calls and [`parse`](Self::parse) do not validate again.
    ///
    /// # Errors
    ///
    /// Returns [`Utf8Error`] if source is not valid UTF-8.
    #[inline]
    pub fn as_str(&mut self) -> Result<&'a str, Utf8Error> {
        if !self.is_valid_utf8 {
            self.validate_utf8()?;
        }

        // SAFETY: Source bytes are valid UTF-8.
        // Either that was already known, or `validate_utf8` just checked it.
        Ok(unsafe { str::from_utf8_unchecked(self.as_bytes()) })
    }

    /// Check that source bytes are valid UTF-8, and record that they are.
    ///
    /// # Errors
    ///
    /// Returns [`Utf8Error`] if source bytes are not valid UTF-8.
    fn validate_utf8(&mut self) -> Result<(), Utf8Error> {
        let bytes = self.as_bytes();

        // `simdutf8` is faster than `str::from_utf8`, but its error doesn't say where
        // the invalid bytes are. If validation fails, validate again with `str::from_utf8`,
        // to get an error which does.
        if basic::from_utf8(bytes).is_err() {
            str::from_utf8(bytes)?;
        }

        self.is_valid_utf8 = true;
        Ok(())
    }
}

/// Get [`Layout`] for `len` bytes of source, followed by [`PADDING`] bytes of padding,
/// aligned on [`ALIGNMENT`].
///
/// Returns `None` if `len` + [`PADDING`], rounded up to a multiple of [`ALIGNMENT`],
/// exceeds `isize::MAX` (the max size of an allocation).
///
/// [`PADDING`]: Source::PADDING
/// [`ALIGNMENT`]: Source::ALIGNMENT
fn padded_layout(len: usize) -> Option<Layout> {
    let size = len.checked_add(Source::PADDING)?;
    Layout::from_size_align(size, Source::ALIGNMENT).ok()
}
