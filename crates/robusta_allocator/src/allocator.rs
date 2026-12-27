// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_allocator/src/allocator.rs

use std::{alloc::Layout, ptr::NonNull};

use crate::arena::Arena;

/// Owns the bump arena for one source file at a time.
#[derive(Default)]
pub struct Allocator {
    arena: Arena,
}

impl Allocator {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocate `value` in the arena and return a mutable reference to it.
    //
    // `#[inline(always)]` because this is a very hot path and `Arena::alloc` is a very small function.
    // We always want it to be inlined.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    pub fn alloc<T>(&self, value: T) -> &mut T {
        const { assert!(!std::mem::needs_drop::<T>(), "Cannot allocate Drop type in arena") };

        self.arena.alloc(value)
    }

    /// Copy a string slice into this [`Allocator`] and return a reference to it.
    //
    // `#[inline(always)]` because this is a hot path and `Arena::alloc_str` is a very small function.
    // We always want it to be inlined.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    pub fn alloc_str<'alloc>(&'alloc self, src: &str) -> &'alloc str {
        self.arena.alloc_str(src)
    }

    /// Allocate space for an object with the given [`Layout`].
    ///
    /// The returned pointer points at uninitialized memory, and should be initialized with
    /// [`std::ptr::write`].
    ///
    /// # Panics
    ///
    /// Panics if reserving space matching `layout` fails.
    //
    // `#[inline(always)]` because this is a hot path and `Arena::alloc_layout` is a very small function.
    // We always want it to be inlined.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    pub fn alloc_layout(&self, layout: Layout) -> NonNull<u8> {
        self.arena.alloc_layout(layout)
    }

    /// Reset this allocator.
    ///
    /// Performs mass deallocation on everything allocated in it by moving the bump cursor back to
    /// the start of its chunk. Keeps only the most recent chunk, which is also the largest, and
    /// returns the others to the system allocator. Does not run any `Drop` implementations.
    #[inline]
    pub fn reset(&mut self) {
        self.arena.reset();
    }

    /// Calculate the total capacity of this [`Allocator`] including all chunks, in bytes.
    ///
    /// This is the memory the allocator owns, not the size of the data allocated in it.
    /// For the latter, use [`used_bytes`](Self::used_bytes).
    #[inline]
    pub fn capacity(&self) -> usize {
        self.arena.allocated_bytes()
    }

    /// Calculate the total size of data used in this [`Allocator`], in bytes.
    ///
    /// This is the memory that has been used, including padding, not the memory the allocator
    /// owns. For the latter, use [`capacity`](Self::capacity).
    #[inline]
    pub fn used_bytes(&self) -> usize {
        self.arena.used_bytes()
    }

    /// The backing arena used by this crate's guarded collection wrappers.
    #[inline]
    pub(crate) fn arena(&self) -> &Arena {
        &self.arena
    }
}
