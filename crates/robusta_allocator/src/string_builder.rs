// Adapted from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/crates/oxc_allocator/src/string_builder.rs

// Most methods are small and cheap. We always want them to be inlined.
#![expect(clippy::inline_always)]

use std::{
    alloc::Layout,
    cmp, mem,
    ptr::{self, NonNull},
    slice, str,
};

use allocator_api2::alloc::{self, handle_alloc_error};

use crate::Allocator;

/// Default minimum capacity
const DEFAULT_MIN_CAPACITY: usize = 8;
const _: () = {
    assert!(DEFAULT_MIN_CAPACITY > 0);
    assert!(DEFAULT_MIN_CAPACITY <= isize::MAX as usize);
};

/// String builder.
///
/// Use to construct a string in arena. Once constructed, convert into an immutable `&str` with lifetime
/// of the allocator.
///
/// `StringBuilder` is designed for temporary use while constructing a string. To make [`push_str`]
/// optimally efficient, it is larger than it would be otherwise. It's recommended to convert
/// to a `&str` with [`into_str`] before storing it elsewhere.
///
/// [`push_str`]: Self::push_str
/// [`into_str`]: Self::into_str
pub struct StringBuilder<'a> {
    /// Start of allocation
    start_ptr: NonNull<u8>,
    /// End of string data
    end_ptr: NonNull<u8>,
    /// End of allocation
    end_capacity_ptr: NonNull<u8>,
    /// Allocator
    allocator: &'a Allocator,
}

impl<'a> StringBuilder<'a> {
    /// Create new [`StringBuilder`] which allocates in given `allocator`,
    /// without allocating any capacity for it.
    #[inline(always)]
    pub fn new_in(allocator: &'a Allocator) -> Self {
        let start_ptr = NonNull::dangling();
        Self { start_ptr, end_ptr: start_ptr, end_capacity_ptr: start_ptr, allocator }
    }

    /// Create new [`StringBuilder`], with capacity of `capacity` bytes,
    /// allocated in the given `allocator`.
    ///
    /// # Panics
    /// Panics if `capacity` exceeds `isize::MAX`.
    #[inline]
    pub fn with_capacity_in(capacity: usize, allocator: &'a Allocator) -> Self {
        if capacity == 0 {
            return Self::new_in(allocator);
        }

        let layout = Layout::from_size_align(capacity, 1).expect("`capacity` exceeds `isize::MAX");
        let start_ptr = allocator.arena().alloc_layout(layout);
        // SAFETY: We just allocated `capacity` bytes, starting at `start_ptr`
        let end_capacity_ptr = unsafe { start_ptr.add(capacity) };

        Self { start_ptr, end_ptr: start_ptr, end_capacity_ptr, allocator }
    }

    /// Get number of bytes in the string.
    #[inline(always)]
    pub fn len(&self) -> usize {
        // SAFETY: `end_ptr` is always equal to or after `start_ptr`
        unsafe { self.end_ptr.offset_from_unsigned(self.start_ptr) }
    }

    /// Returns `true` if string is empty.
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.end_ptr == self.start_ptr
    }

    /// Get current capacity of [`StringBuilder`]'s buffer.
    #[inline(always)]
    pub fn capacity(&self) -> usize {
        // SAFETY: `end_capacity_ptr` is always equal to or after `start_ptr`
        unsafe { self.end_capacity_ptr.offset_from_unsigned(self.start_ptr) }
    }

    /// Consume [`StringBuilder`] and produce a `&'a str` with lifetime of the arena.
    #[inline(always)]
    pub fn into_str(self) -> &'a str {
        let s = self.as_str();
        // Extend lifetime to `'a`.
        // SAFETY: String data is stored in arena, so lives as long as the borrow of the arena does
        // (until `Allocator` is reset).
        unsafe { mem::transmute::<&str, &'a str>(s) }
    }

    /// Push bytes to the string, without check for UTF-8 validity.
    ///
    /// # SAFETY
    ///
    /// Caller must ensure either:
    ///
    /// 1. `bytes` contains only ASCII bytes, or
    /// 2. Further calls to `push_bytes_unchecked` and/or other `push` methods complete the UTF-8
    ///    byte sequence, so the buffer ends up containing a valid UTF-8 string.
    #[inline(always)]
    pub unsafe fn push_bytes_unchecked(&mut self, bytes: &[u8]) {
        let len = bytes.len();

        self.reserve(len);

        // SAFETY: `bytes.as_ptr()` is the start of `bytes` slice, so valid for reading `len` bytes.
        // `self.end.as_ptr()` is valid for writing `len` bytes as we just reserved capacity.
        // We're writing to unused part of allocation, so cannot overlap with `bytes`.
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), self.end_ptr.as_ptr(), len) };

        // SAFETY: We reserved extra capacity of `len` bytes, so `end_ptr + len` cannot exceed
        // `end_capacity_ptr`
        self.end_ptr = unsafe { self.end_ptr.add(len) };
    }

    /// Push a `&str` onto end of the string.
    #[inline(always)]
    pub fn push_str(&mut self, s: &str) {
        // SAFETY: Concatenating a `&str` onto end of a valid UTF-8 string results in a valid UTF-8 string
        unsafe { self.push_bytes_unchecked(s.as_bytes()) };
    }

    /// Reserve space for `additional` bytes in the buffer.
    ///
    /// After this call, there's guaranteed to be at least `additional` bytes of excess capacity
    /// in the buffer.
    ///
    /// # Panics
    /// Panics if unable to reserve sufficient capacity.
    #[inline(always)]
    pub fn reserve(&mut self, additional: usize) {
        // SAFETY: `end_capacity` is always equal to or after `end`
        let free_bytes = unsafe { self.end_capacity_ptr.offset_from_unsigned(self.end_ptr) };
        if free_bytes < additional {
            // Insufficient capacity for `additional` bytes. Grow the allocation.
            // SAFETY: We just checked allocation is full to capacity.
            // `additional` can't be 0.
            unsafe { self.grow(additional) };
        }
    }

    /// Grow buffer, so it contains space for at least `additional` bytes.
    ///
    /// # SAFETY
    /// * Allocation must be full to capacity.
    /// * `additional` must be greater than 0.
    #[cold]
    #[inline(never)]
    unsafe fn grow(&mut self, additional: usize) {
        let current_capacity = self.capacity();
        if current_capacity == 0 {
            // Ensure don't allocate less than 8 bytes
            let additional = cmp::max(additional, DEFAULT_MIN_CAPACITY);
            let layout = Layout::from_size_align(additional, 1)
                .expect("attempt to grow `StringBuilder` beyond `isize::MAX` bytes");
            let start_ptr = self.allocator.arena().alloc_layout(layout);
            self.start_ptr = start_ptr;
            self.end_ptr = start_ptr;
            // SAFETY: Just allocated `additional` bytes, starting at `start_ptr`,
            // so `end_capacity_ptr` is end of the allocation
            self.end_capacity_ptr = unsafe { start_ptr.add(additional) };
        } else {
            // At least double the capacity. Don't allocate less than 8 bytes.
            let additional = cmp::max(additional, current_capacity);
            let additional = cmp::max(additional, DEFAULT_MIN_CAPACITY);

            let new_capacity = current_capacity
                .checked_add(additional)
                .expect("attempt to grow `StringBuilder` beyond `isize::MAX` bytes");

            // SAFETY: We already allocated this, so must have a valid layout
            let old_layout = unsafe { Layout::from_size_align_unchecked(current_capacity, 1) };
            let new_layout = Layout::from_size_align(new_capacity, 1)
                .expect("attempt to grow `StringBuilder` beyond `isize::MAX` bytes");

            let len = self.len();

            // SAFETY: Previously allocated at `start_ptr` with `old_layout`.
            // `new_layout` is larger than `old_layout`.
            let new_start_ptr = match unsafe {
                alloc::Allocator::grow(
                    &self.allocator.arena(),
                    self.start_ptr,
                    old_layout,
                    new_layout,
                )
            } {
                Ok(buffer) => buffer.cast::<u8>(),
                Err(_) => handle_alloc_error(new_layout),
            };

            self.start_ptr = new_start_ptr;
            // SAFETY: `len` is always less than or equal to capacity.
            // Capacity has now increased, so `len` is less than capacity.
            // So `new_start_ptr + len` is in bounds.
            self.end_ptr = unsafe { new_start_ptr.add(len) };
            // SAFETY: Just allocated `new_capacity` bytes, so `new_start_ptr + new_capacity`
            // is end of the allocation
            self.end_capacity_ptr = unsafe { new_start_ptr.add(new_capacity) };
        }
    }

    /// Get string as a `&str`.
    #[inline(always)]
    pub fn as_str(&self) -> &str {
        // SAFETY: Slice between `start` and `end` is within the same allocation.
        // All bytes between `start` and `end` are initialized, and form a valid UTF-8 string.
        unsafe {
            let len = self.len();
            let slice = slice::from_raw_parts(self.start_ptr.as_ptr(), len);
            str::from_utf8_unchecked(slice)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_str_grows_past_capacity() {
        let allocator = Allocator::new();

        let mut s = StringBuilder::new_in(&allocator);
        assert_eq!(s.capacity(), 0);
        s.push_str("foo");
        assert_eq!(s.capacity(), DEFAULT_MIN_CAPACITY);
        s.push_str("barbaz!");
        assert_eq!(s.capacity(), 2 * DEFAULT_MIN_CAPACITY);
        assert_eq!(s.into_str(), "foobarbaz!");

        let mut s = StringBuilder::with_capacity_in(3, &allocator);
        s.push_str("ab");
        assert_eq!(s.capacity(), 3);
        s.push_str("cdé");
        assert_eq!(s.len(), 6);
        assert_eq!(s.into_str(), "abcdé");
    }
}
