// Directory adapted from https://github.com/oxc-project/oxc/tree/cd7728abdb83a340005ad07a9dd02a5754706ac0/crates/oxc_allocator/src/vec2

// Copyright 2014 The Rust Project Developers. See the COPYRIGHT
// file at the top-level directory of this distribution and at
// http://rust-lang.org/COPYRIGHT.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or http://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! A contiguous growable array type with arena-allocated contents, written
//! [`Vec<'a, T, A>`].
//!
//! This module is a fork of the [`std::vec`] module, that uses an arena allocator.
//!
//! [`Vec<'a, T, A>`]: Vec
//! [`std::vec`]: mod@std::vec

#![expect(clippy::checked_conversions, clippy::cast_sign_loss, clippy::cast_possible_wrap)]

use std::{
    fmt::{self, Debug},
    hint::assert_unchecked,
    marker::PhantomData,
    mem, ops,
    ptr::{self, NonNull},
    slice,
};

use crate::alloc::Alloc;

mod raw_vec;
use raw_vec::RawVec;

fn offset_from<T>(p: *const T, origin: *const T) -> isize
where
    T: Sized,
{
    let pointee_size = size_of::<T>();
    assert!(0 < pointee_size && pointee_size <= isize::MAX as usize);

    // This is the same sequence that Clang emits for pointer subtraction.
    // It can be neither `nsw` nor `nuw` because the input is treated as
    // unsigned but then the output is treated as signed, so neither works.
    let d = isize::wrapping_sub(p as _, origin as _);
    d / (pointee_size as isize)
}

/// A contiguous growable array type, written `Vec<'a, T, A>` but pronounced 'vector'.
///
/// Elements are not dropped, and the buffer is not freed, when the `Vec` is dropped.
#[repr(transparent)]
pub struct Vec<'a, T: 'a, A: Alloc> {
    buf: RawVec<'a, T, A>,
}

////////////////////////////////////////////////////////////////////////////////
// Inherent methods
////////////////////////////////////////////////////////////////////////////////

impl<'a, T: 'a, A: Alloc> Vec<'a, T, A> {
    /// Constructs a new, empty `Vec<'a, T>`.
    ///
    /// The vector will not allocate until elements are pushed onto it.
    #[inline]
    pub fn new_in(alloc: &'a A) -> Vec<'a, T, A> {
        Vec { buf: RawVec::new_in(alloc) }
    }

    /// Constructs a new, empty `Vec<'a, T>` with the specified capacity.
    ///
    /// The vector will be able to hold exactly `capacity` elements without
    /// reallocating. If `capacity` is 0, the vector will not allocate.
    #[inline]
    pub fn with_capacity_in(capacity: usize, alloc: &'a A) -> Vec<'a, T, A> {
        Vec { buf: RawVec::with_capacity_in(capacity, alloc) }
    }

    /// Creates a `Vec<'a, T>` directly from a pointer, a length, and a capacity.
    ///
    /// # SAFETY
    ///
    /// Same requirements as [`RawVec::from_raw_parts_in`].
    #[inline]
    pub unsafe fn from_raw_parts_in(
        ptr: NonNull<T>,
        length: usize,
        capacity: usize,
        alloc: &'a A,
    ) -> Vec<'a, T, A> {
        // SAFETY: Caller guarantees `from_raw_parts_in`'s requirements
        let buf = unsafe { RawVec::from_raw_parts_in(ptr, length, capacity, alloc) };
        Vec { buf }
    }

    /// Get number of elements in the vector as a `usize`.
    #[inline]
    fn len_usize(&self) -> usize {
        self.buf.len_usize()
    }

    /// Get number of elements in the vector as a `u32`.
    #[inline]
    fn len_u32(&self) -> u32 {
        self.buf.len_u32()
    }

    /// Returns the number of elements the vector can hold without reallocating.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.buf.capacity_u32() as usize
    }

    /// Get capacity of the vector as a `u32`.
    #[inline]
    fn capacity_u32(&self) -> u32 {
        self.buf.capacity_u32()
    }

    /// Sets the length of a vector.
    ///
    /// This will explicitly set the size of the vector, without actually modifying its buffers,
    /// so it is up to the caller to ensure that the vector is actually the specified size.
    ///
    /// # SAFETY
    ///
    /// * `new_len` must be less than or equal to `u32::MAX`.
    /// * `new_len` must be less than or equal to the vector's capacity.
    /// * The elements at `old_len..new_len` must be initialized.
    #[inline]
    pub unsafe fn set_len(&mut self, new_len: usize) {
        // Caller guarantees `new_len <= u32::MAX`, so `new_len as u32` cannot truncate `new_len`
        #[expect(clippy::cast_possible_truncation)]
        let new_len = new_len as u32;
        self.buf.set_len(new_len);
    }

    /// Reserves capacity for at least `additional` more elements to be inserted
    /// in the given `Vec<'a, T>`. The collection may reserve more space to avoid
    /// frequent reallocations. Does nothing if capacity is already sufficient.
    ///
    /// # Panics
    ///
    /// Panics if the new capacity exceeds `isize::MAX` or `u32::MAX` bytes.
    pub fn reserve(&mut self, additional: usize) {
        self.buf.reserve(self.len_u32(), additional);
    }

    /// Reserves the minimum capacity for exactly `additional` more elements to
    /// be inserted in the given `Vec<'a, T>`. After calling `reserve_exact`,
    /// capacity will be greater than or equal to `self.len() + additional`.
    /// Does nothing if the capacity is already sufficient.
    ///
    /// Prefer `reserve` if future insertions are expected.
    ///
    /// # Panics
    ///
    /// Panics if the new capacity exceeds `isize::MAX` or `u32::MAX` bytes.
    pub fn reserve_exact(&mut self, additional: usize) {
        self.buf.reserve_exact(self.len_u32(), additional);
    }

    /// Converts the vector into `&'a [T]`.
    pub fn into_arena_slice(self) -> &'a [T] {
        // SAFETY: The first `len` elements are initialized. The buffer belongs to the arena,
        // so it lives for `'a`, and `self` is consumed, so nothing can write to it.
        unsafe {
            let ptr = self.as_ptr();
            let len = self.len_usize();
            // Don't need `mem::forget(self)` here, because `Vec` does not implement `Drop`.
            slice::from_raw_parts(ptr, len)
        }
    }

    /// Shortens the vector, keeping the first `len` elements.
    ///
    /// If `len` is greater than the vector's current length, this has no effect.
    pub fn truncate(&mut self, len: usize) {
        let current_len = self.len_usize();
        if len < current_len {
            // SAFETY: `len` is less than current len, so cannot be greater than `u32::MAX`,
            // and cannot be greater than the capacity.
            // We are shrinking `len`, so there are no concerns about initialized elements.
            unsafe { self.set_len(len) };
        }
    }

    /// Extracts a slice containing the entire vector.
    ///
    /// Equivalent to `&s[..]`.
    #[inline]
    pub fn as_slice(&self) -> &[T] {
        self
    }

    /// Returns a raw pointer to the vector's buffer, or a dangling raw pointer
    /// valid for zero sized reads if the vector didn't allocate.
    ///
    /// Modifying the vector may cause its buffer to be reallocated,
    /// which would also make any pointers to it invalid.
    #[inline]
    pub fn as_ptr(&self) -> *const T {
        // We shadow the slice method of the same name to avoid going through
        // `deref`, which creates an intermediate reference.
        let ptr = self.buf.ptr();
        // SAFETY: `ptr` is derived from a `NonNull<T>`
        unsafe { assert_unchecked(!ptr.is_null()) };
        ptr
    }

    /// Returns an unsafe mutable pointer to the vector's buffer, or a dangling
    /// raw pointer valid for zero sized reads if the vector didn't allocate.
    ///
    /// Modifying the vector may cause its buffer to be reallocated,
    /// which would also make any pointers to it invalid.
    #[expect(clippy::needless_pass_by_ref_mut)]
    #[inline]
    pub fn as_mut_ptr(&mut self) -> *mut T {
        // We shadow the slice method of the same name to avoid going through
        // `deref_mut`, which creates an intermediate reference.
        let ptr = self.buf.ptr();
        // SAFETY: `ptr` is derived from a `NonNull<T>`
        unsafe { assert_unchecked(!ptr.is_null()) };
        ptr
    }

    /// Appends an element to the back of a vector.
    ///
    /// See also [`push_fast`].
    ///
    /// # Panics
    ///
    /// Panics if the new capacity exceeds `isize::MAX` or `u32::MAX` bytes.
    ///
    /// [`push_fast`]: Self::push_fast
    #[inline]
    pub fn push(&mut self, value: T) {
        if self.len_u32() == self.capacity_u32() {
            self.buf.grow_one();
        }
        // SAFETY: There is spare capacity for at least 1 more element, so `end` is in bounds
        // of the buffer. The element at `end` is initialized before `len` is increased.
        unsafe {
            let end = self.buf.ptr().add(self.len_usize());
            ptr::write(end, value);
            self.buf.increase_len(1);
        }
    }

    /// Appends an element to the back of a vector, when it's likely that there's sufficient capacity.
    ///
    /// This method is equivalent to [`push`] except that it is optimized for the case where there's
    /// capacity for at least one more element, without needing to grow.
    ///
    /// When you're dealing with a large `Vec` which grows infrequently, this method can be faster.
    ///
    /// # Panics
    ///
    /// Panics if the new capacity exceeds `isize::MAX` or `u32::MAX` bytes.
    ///
    /// [`push`]: Self::push
    #[inline]
    pub fn push_fast(&mut self, value: T) {
        #[expect(clippy::if_not_else)]
        if self.len_u32() != self.capacity_u32() {
            // SAFETY: There is capacity for at least 1 more element, so `end` is in bounds
            // of the buffer. The element at `end` is initialized before `len` is increased.
            unsafe {
                let end = self.buf.ptr().add(self.len_usize());
                ptr::write(end, value);
                self.buf.increase_len(1);
            }
        } else {
            // At capacity. Grow.
            // This branch is rarely taken, so marked as `#[cold]` and `#[inline(never)]`.
            #[cold]
            #[inline(never)]
            fn push_slow<T, A: Alloc>(v: &mut Vec<'_, T, A>, value: T) {
                v.buf.grow_one();

                // SAFETY: `grow_one` made capacity for at least 1 more element, so `end` is in bounds
                // of the buffer. The element at `end` is initialized before `len` is increased.
                unsafe {
                    let end = v.buf.ptr().add(v.len_usize());
                    ptr::write(end, value);
                    v.buf.increase_len(1);
                }
            }

            push_slow(self, value);
        }
    }

    /// Removes the last element from a vector and returns it, or [`None`] if it
    /// is empty.
    #[inline]
    pub fn pop(&mut self) -> Option<T> {
        if self.len_u32() == 0 {
            None
        } else {
            // SAFETY: The vector is not empty, so its last element is initialized.
            // `len` is decreased first, so the element cannot be read again.
            unsafe {
                self.buf.decrease_len(1);
                Some(ptr::read(self.as_ptr().add(self.len_usize())))
            }
        }
    }
}

////////////////////////////////////////////////////////////////////////////////
// Common trait implementations for Vec
////////////////////////////////////////////////////////////////////////////////

impl<'a, T: 'a, A: Alloc> ops::Deref for Vec<'a, T, A> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        // SAFETY: The first `len` elements are initialized
        unsafe {
            let p = self.buf.ptr();
            slice::from_raw_parts(p, self.len_usize())
        }
    }
}

impl<'a, T: 'a, A: Alloc> ops::DerefMut for Vec<'a, T, A> {
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: The first `len` elements are initialized, and `&mut self` makes access exclusive
        unsafe {
            let ptr = self.buf.ptr();
            slice::from_raw_parts_mut(ptr, self.len_usize())
        }
    }
}

impl<'a, T: 'a, A: Alloc> IntoIterator for Vec<'a, T, A> {
    type Item = T;
    type IntoIter = IntoIter<'a, T>;

    /// Creates a consuming iterator, that is, one that moves each value out of
    /// the vector (from start to end). The vector cannot be used after calling
    /// this.
    #[inline]
    fn into_iter(mut self) -> IntoIter<'a, T> {
        let begin = self.as_mut_ptr();
        let end = if size_of::<T>() == 0 {
            // `end` only counts the elements left, and is never read through
            begin.wrapping_byte_add(self.len_usize())
        } else {
            // SAFETY: `end` is one past the last element, so in bounds of the buffer
            unsafe { begin.add(self.len_usize()) }
        };
        IntoIter { phantom: PhantomData, ptr: begin, end }
    }
}

impl<'a, T, A: Alloc> IntoIterator for &'a Vec<'_, T, A> {
    type Item = &'a T;
    type IntoIter = slice::Iter<'a, T>;

    fn into_iter(self) -> slice::Iter<'a, T> {
        self.iter()
    }
}

impl<'a, T, A: Alloc> IntoIterator for &'a mut Vec<'_, T, A> {
    type Item = &'a mut T;
    type IntoIter = slice::IterMut<'a, T>;

    fn into_iter(self) -> slice::IterMut<'a, T> {
        self.iter_mut()
    }
}

impl<'a, T: 'a, A: Alloc> Vec<'a, T, A> {
    #[track_caller]
    fn extend_desugared<I: Iterator<Item = T>>(&mut self, mut iterator: I) {
        // This function should be the moral equivalent of:
        //
        //      for item in iterator {
        //          self.push(item);
        //      }
        //
        // Keep `ptr`, `len`, and `cap` in locals and only sync `self.len` before reallocating
        // and on loop exit. Unlike `std::vec::Vec`, `robusta_allocator::Vec` forbids `Drop` elements
        // at compile time, so a panic in `iterator.next()` cannot leak elements written so far.
        let mut ptr = self.as_mut_ptr();
        let mut len = self.len_usize();
        let mut cap = self.capacity_u32() as usize;

        while let Some(element) = iterator.next() {
            if len == cap {
                // This reallocation path is rarely taken, especially with prior reservation,
                // so mark it `#[cold]` and `#[inline(never)]` helps the compiler optimize the
                // common case, and prevents this cold path from being inlined to the `while` loop,
                // which increases the execution instructions and hits the performance.
                #[cold]
                #[inline(never)]
                fn reserve_slow<T, A: Alloc>(v: &mut Vec<T, A>, len: usize, additional: usize) {
                    // SAFETY: `len` equals the capacity, and all elements in `0..len` are initialized
                    unsafe { v.set_len(len) };
                    v.reserve(additional);
                }

                let (lower, _) = iterator.size_hint();
                reserve_slow(self, len, lower.saturating_add(1));
                ptr = self.as_mut_ptr();
                cap = self.capacity_u32() as usize;
            }
            // SAFETY: `len < cap`, so `ptr.add(len)` is in bounds of the buffer
            unsafe {
                ptr::write(ptr.add(len), element);
            }
            len += 1;
        }

        // SAFETY: `len <= cap <= u32::MAX` and all elements in `0..len` are initialized.
        unsafe { self.set_len(len) };
    }
}

/// Reserve the lower bound up front so the write loop can be vectorized without
/// per-element capacity checks. Only publish the elements the iterator produced.
impl<T, A: Alloc> Extend<T> for Vec<'_, T, A> {
    #[inline]
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        // Keep the copy loop in a separate helper taking a destination slice parameter so LLVM
        // emits `noalias` metadata on `dst`, allowing slice iterators to vectorize without an
        // overlap check.
        #[expect(clippy::inline_always)]
        #[inline(always)]
        fn write_from_iter<T, I: Iterator<Item = T>>(
            iterator: &mut I,
            dst: &mut [mem::MaybeUninit<T>],
        ) -> usize {
            let mut written = 0;
            for slot in dst {
                let Some(item) = iterator.next() else {
                    break;
                };
                slot.write(item);
                written += 1;
            }
            written
        }

        #[cold]
        #[inline(never)]
        fn extend_tail<T, A: Alloc>(
            v: &mut Vec<'_, T, A>,
            extra: T,
            iterator: impl Iterator<Item = T>,
        ) {
            v.push(extra);
            v.extend_desugared(iterator);
        }

        let mut iterator = iter.into_iter();
        let (lower, upper) = iterator.size_hint();
        if lower > 0 && size_of::<T>() > 0 {
            self.reserve(lower);
            let old_len = self.len_usize();
            // SAFETY: `self.reserve(lower)` guarantees `old_len + lower <= self.capacity()`,
            // so `dst` is valid for writes of `lower` elements.
            let dst = unsafe {
                slice::from_raw_parts_mut(
                    self.as_mut_ptr().add(old_len).cast::<mem::MaybeUninit<T>>(),
                    lower,
                )
            };
            let written = write_from_iter(&mut iterator, dst);
            // `written <= lower`, and `old_len + lower <= u32::MAX` (checked by `self.reserve(lower)`).
            #[expect(clippy::cast_possible_truncation)]
            let written_u32 = written as u32;
            self.buf.increase_len(written_u32);
            if written < lower {
                return;
            }
            if upper == Some(lower) {
                // Exact-size iterators (e.g. `slice::Iter`) are already exhausted here; keep the
                // fallback for inaccurate `size_hint` implementations out-of-line.
                if let Some(extra) = iterator.next() {
                    extend_tail(self, extra, iterator);
                }
                return;
            }
        }
        self.extend_desugared(iterator);
    }
}

////////////////////////////////////////////////////////////////////////////////
// Misc
////////////////////////////////////////////////////////////////////////////////

impl<'a, T: 'a + Debug, A: Alloc> Debug for Vec<'a, T, A> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        Debug::fmt(&**self, f)
    }
}

////////////////////////////////////////////////////////////////////////////////
// Iterators
////////////////////////////////////////////////////////////////////////////////

/// An iterator that moves out of a vector.
///
/// This `struct` is created by the `into_iter` method on [`Vec`]
/// (provided by the [`IntoIterator`] trait).
pub struct IntoIter<'a, T> {
    phantom: PhantomData<&'a [T]>,
    ptr: *const T,
    end: *const T,
}

impl<T: Debug> Debug for IntoIter<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_tuple("IntoIter").field(&self.as_slice()).finish()
    }
}

impl<'a, T: 'a> IntoIter<'a, T> {
    /// Returns the remaining items of this iterator as a slice.
    pub fn as_slice(&self) -> &[T] {
        // SAFETY: The elements from `ptr` up to `end` are initialized, and not yet moved out
        unsafe { slice::from_raw_parts(self.ptr, self.len()) }
    }
}

impl<'a, T: 'a> Iterator for IntoIter<'a, T> {
    type Item = T;

    #[inline]
    fn next(&mut self) -> Option<T> {
        // SAFETY: `ptr` has not reached `end`, so points to an initialized element.
        // `ptr` is advanced past the element, so it cannot be read again.
        // The vector held a value for each ZST made up here.
        unsafe {
            if self.ptr == self.end {
                None
            } else if size_of::<T>() == 0 {
                // Count down `end`, so `ptr` stays aligned
                self.end = self.end.wrapping_byte_sub(1);

                // Make up a value of this ZST.
                Some(mem::zeroed())
            } else {
                let old = self.ptr;
                self.ptr = self.ptr.add(1);

                Some(ptr::read(old))
            }
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let exact = if size_of::<T>() == 0 {
            (self.end as usize).wrapping_sub(self.ptr as usize)
        } else {
            offset_from(self.end, self.ptr) as usize
        };
        (exact, Some(exact))
    }
}

impl<'a, T: 'a> ExactSizeIterator for IntoIter<'a, T> {}

#[cfg(test)]
mod tests {
    use crate::arena::Arena;

    use super::*;

    struct BadHintIter<I> {
        inner: I,
        hint: (usize, Option<usize>),
    }

    impl<I: Iterator> Iterator for BadHintIter<I> {
        type Item = I::Item;

        fn next(&mut self) -> Option<Self::Item> {
            self.inner.next()
        }

        fn size_hint(&self) -> (usize, Option<usize>) {
            self.hint
        }
    }

    #[test]
    fn extend_desugared_empty_growth_and_prereserved() {
        let arena = Arena::new();
        let mut vec: Vec<u32, _> = Vec::new_in(&arena);

        vec.extend(core::iter::empty::<u32>());
        assert!(vec.is_empty());

        vec.extend((0..100).filter(|value| value % 2 == 0));
        assert_eq!(vec.len(), 50);
        assert_eq!(vec[0], 0);
        assert_eq!(vec[49], 98);

        let mut reserved: Vec<u32, _> = Vec::with_capacity_in(16, &arena);
        let ptr_before = reserved.as_ptr();
        reserved.extend(0..16);
        assert_eq!(reserved.as_ptr(), ptr_before);
        assert_eq!(reserved.capacity_u32(), 16);
        assert_eq!(*reserved, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
    }

    #[test]
    fn extend_desugared_zst_and_bad_size_hints() {
        let arena = Arena::new();

        let mut zst_vec: Vec<(), _> = Vec::new_in(&arena);
        zst_vec.extend(core::iter::repeat_n((), 25));
        assert_eq!(zst_vec.len(), 25);
        assert_eq!(*zst_vec, [(); 25]);

        let mut under_vec: Vec<u32, _> = Vec::new_in(&arena);
        under_vec.extend(BadHintIter { inner: 0..40u32, hint: (0, Some(2)) });
        assert_eq!(under_vec.len(), 40);
        assert_eq!(under_vec[39], 39);

        let mut short_hint: Vec<u32, _> = Vec::new_in(&arena);
        short_hint.extend([10]);
        short_hint.extend(BadHintIter { inner: 1..5u32, hint: (2, Some(2)) });
        assert_eq!(*short_hint, [10, 1, 2, 3, 4]);

        short_hint.extend(BadHintIter { inner: 5..9u32, hint: (2, Some(6)) });
        assert_eq!(*short_hint, [10, 1, 2, 3, 4, 5, 6, 7, 8]);

        let mut over_vec: Vec<u32, _> = Vec::new_in(&arena);
        over_vec.extend(BadHintIter { inner: 0..5u32, hint: (64, Some(64)) });
        assert_eq!(*over_vec, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn extend_desugared_panic_preserves_valid_prefix() {
        let arena = Arena::new();
        let mut vec = Vec::new_in(&arena);
        vec.extend([10u32, 20]);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            vec.extend((0..10u32).map(|value| {
                assert!(value != 5, "boom");
                value + 100
            }));
        }));
        assert!(result.is_err());
        assert!(vec.starts_with(&[10, 20]));
        assert!(vec.len() <= 7);
        for &item in &vec[2..] {
            assert!((100..105).contains(&item));
        }
    }
}
