// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_allocator/src/vec.rs

//! Arena Vec.

// All methods which just delegate to inner `Vec`'s methods marked `#[inline(always)]`
#![expect(clippy::inline_always)]

use std::{
    fmt::{self, Debug},
    ops,
};

use crate::{GetAllocator, arena::Arena, vec2::Vec as InnerVecGeneric};

type InnerVec<'a, T> = InnerVecGeneric<'a, T, Arena>;

/// A `Vec` without [`Drop`], which stores its data in the arena allocator.
///
/// # No `Drop`s
///
/// Objects allocated into Robusta memory arenas are never [`Dropped`](Drop). Memory is released in bulk
/// when the allocator is dropped, without dropping the individual objects in the arena.
///
/// Therefore, it would produce a memory leak if you allocated [`Drop`] types into the arena
/// which own memory allocations outside the arena.
///
/// Static checks make this impossible to do. [`Vec::new_in`] and all other methods which create
/// a [`Vec`] will refuse to compile if called with a [`Drop`] type.
#[repr(transparent)]
pub struct Vec<'alloc, T>(InnerVec<'alloc, T>);

impl<'alloc, T> Vec<'alloc, T> {
    /// Const assertion that `T` is not `Drop`.
    /// Must be referenced in all methods which create a `Vec`.
    const ASSERT_T_IS_NOT_DROP: () =
        assert!(!std::mem::needs_drop::<T>(), "Cannot create a Vec<T> where T is a Drop type");

    /// Constructs a new, empty `Vec<T>`.
    ///
    /// The vector will not allocate until elements are pushed onto it.
    #[inline(always)]
    pub fn new_in(allocator: &impl GetAllocator<'alloc>) -> Self {
        const { Self::ASSERT_T_IS_NOT_DROP };

        Self(InnerVec::new_in(allocator.allocator().arena()))
    }

    /// Constructs a new, empty `Vec<T>` with at least the specified capacity
    /// with the provided allocator.
    ///
    /// If `capacity` is 0, the vector will not allocate.
    ///
    /// # Panics
    ///
    /// Panics if the new capacity exceeds `isize::MAX` or `u32::MAX` bytes.
    #[inline(always)]
    pub fn with_capacity_in(capacity: usize, allocator: &impl GetAllocator<'alloc>) -> Self {
        const { Self::ASSERT_T_IS_NOT_DROP };

        Self(InnerVec::with_capacity_in(capacity, allocator.allocator().arena()))
    }

    /// Create a new [`Vec`] whose elements are taken from an iterator and
    /// allocated in the given `allocator`.
    ///
    /// This is behaviorally identical to [`FromIterator::from_iter`].
    #[inline]
    pub fn from_iter_in(
        iter: impl IntoIterator<Item = T>,
        allocator: &impl GetAllocator<'alloc>,
    ) -> Self {
        const { Self::ASSERT_T_IS_NOT_DROP };

        let iter = iter.into_iter();
        let hint = iter.size_hint();
        let capacity = hint.1.unwrap_or(hint.0);
        let mut vec = InnerVec::with_capacity_in(capacity, allocator.allocator().arena());
        vec.extend(iter);
        Self(vec)
    }

    /// Converts [`Vec<T>`] into [`&'alloc [T]`].
    #[inline]
    pub fn into_arena_slice(self) -> &'alloc [T] {
        self.0.into_arena_slice()
    }
}

impl<'alloc, T> ops::Deref for Vec<'alloc, T> {
    type Target = InnerVec<'alloc, T>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'alloc, T> ops::DerefMut for Vec<'alloc, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut InnerVec<'alloc, T> {
        &mut self.0
    }
}

impl<'alloc, T> IntoIterator for Vec<'alloc, T> {
    type IntoIter = <InnerVec<'alloc, T> as IntoIterator>::IntoIter;
    type Item = T;

    #[inline(always)]
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'i, T> IntoIterator for &'i Vec<'_, T> {
    type IntoIter = std::slice::Iter<'i, T>;
    type Item = &'i T;

    #[inline(always)]
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'i, T> IntoIterator for &'i mut Vec<'_, T> {
    type IntoIter = std::slice::IterMut<'i, T>;
    type Item = &'i mut T;

    #[inline(always)]
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}

impl<T: Debug> Debug for Vec<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_tuple("Vec").field(&self.0).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Allocator;

    #[test]
    fn vec_with_capacity() {
        let allocator = Allocator::default();
        let allocator = &allocator;
        let v: Vec<i32> = Vec::with_capacity_in(10, &allocator);
        assert!(v.is_empty());
    }

    #[test]
    fn vec_debug() {
        let allocator = Allocator::default();
        let allocator = &allocator;
        let mut v = Vec::new_in(&allocator);
        v.push("x");
        let v = format!("{v:?}");
        assert_eq!(v, "Vec([\"x\"])");
    }

    #[test]
    fn lifetime_variance() {
        fn _assert_vec_variant_lifetime<'a: 'b, 'b, T>(program: Vec<'a, T>) -> Vec<'b, T> {
            program
        }
    }

    /// A non-`Copy`, non-`Drop` element, so the tests exercise moves rather
    /// than the compiler's freedom to duplicate a `Copy` value.
    #[derive(Debug, PartialEq, Eq)]
    struct Moved(u32);

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn the_header_stays_packed_at_three_words() {
        assert_eq!(size_of::<Vec<'_, u8>>(), 24, "a wider header is repeated in every list field");
        assert_eq!(align_of::<Vec<'_, u8>>(), 8);
        assert_eq!(size_of::<Vec<'_, [u8; 37]>>(), 24, "the header does not vary with the element");
    }

    #[test]
    #[cfg(target_pointer_width = "32")]
    fn the_header_stays_packed_at_four_words() {
        assert_eq!(size_of::<Vec<'_, u8>>(), 16);
        assert_eq!(align_of::<Vec<'_, u8>>(), 4);
    }

    #[test]
    fn requested_capacity_absorbs_that_many_pushes_without_moving_the_buffer() {
        let allocator = &Allocator::new();
        let mut vector = Vec::with_capacity_in(8, &allocator);
        let buffer = vector.as_ptr();

        for value in 0..8_u32 {
            vector.push(Moved(value));
        }

        assert_eq!(vector.as_ptr(), buffer, "a reserved buffer must absorb its own capacity");
        assert_eq!(vector.len(), 8);
    }

    #[test]
    fn set_len_moves_a_tail_copied_through_the_raw_buffer() {
        let allocator = &Allocator::new();
        let mut vector = Vec::from_iter_in((0..4_u32).map(Moved), &allocator);
        let mut tail = Vec::with_capacity_in(2, &allocator);

        // SAFETY: `tail` has room for the two elements past index 2, which move
        // into it while `vector` forgets them.
        unsafe {
            std::ptr::copy_nonoverlapping(vector.as_ptr().add(2), tail.as_mut_ptr(), 2);
            tail.set_len(2);
            vector.set_len(2);
        }

        assert_eq!(vector.as_slice(), &[Moved(0), Moved(1)]);
        assert_eq!(tail.as_slice(), &[Moved(2), Moved(3)]);
    }

    #[test]
    fn zero_capacity_is_a_legal_request() {
        let allocator = &Allocator::new();
        let mut vector = Vec::with_capacity_in(0, &allocator);

        assert!(vector.is_empty());
        vector.push(Moved(1));
        assert_eq!(vector.as_slice(), &[Moved(1)]);
    }

    #[test]
    fn pop_returns_elements_in_reverse_and_then_none() {
        let allocator = &Allocator::new();
        let mut vector = Vec::from_iter_in((0..3_u32).map(Moved), &allocator);

        assert_eq!(vector.pop(), Some(Moved(2)));
        assert_eq!(vector.pop(), Some(Moved(1)));
        assert_eq!(vector.pop(), Some(Moved(0)));
        assert_eq!(vector.pop(), None);
        assert!(vector.is_empty());
    }

    #[test]
    fn truncate_shortens_and_ignores_a_length_it_already_satisfies() {
        let allocator = &Allocator::new();
        let mut vector = Vec::from_iter_in((0..5_u32).map(Moved), &allocator);

        vector.truncate(2);
        assert_eq!(vector.as_slice(), &[Moved(0), Moved(1)]);

        vector.truncate(9);
        assert_eq!(vector.as_slice(), &[Moved(0), Moved(1)], "truncating past the end is a no-op");

        vector.truncate(0);
        assert!(vector.is_empty());
    }

    #[test]
    fn the_three_iteration_forms_all_visit_every_element() {
        let allocator = &Allocator::new();
        let mut vector = Vec::from_iter_in((0..4_u32).map(Moved), &allocator);

        let borrowed: std::vec::Vec<u32> = (&vector).into_iter().map(|element| element.0).collect();
        assert_eq!(borrowed, [0, 1, 2, 3]);

        for element in &mut vector {
            element.0 *= 2;
        }

        let owned: std::vec::Vec<u32> = vector.into_iter().map(|element| element.0).collect();
        assert_eq!(owned, [0, 2, 4, 6]);
    }

    #[test]
    fn into_arena_slice_outlives_the_vector_it_came_from() {
        let allocator = &Allocator::new();

        let slice: &[Moved] = {
            let vector = Vec::from_iter_in((0..3_u32).map(Moved), &allocator);
            vector.into_arena_slice()
        };

        assert_eq!(slice, &[Moved(0), Moved(1), Moved(2)]);
    }

    #[test]
    fn an_empty_vector_still_yields_a_usable_arena_slice() {
        let allocator = &Allocator::new();
        let slice = Vec::<Moved>::new_in(&allocator).into_arena_slice();

        assert_eq!(slice, []);
    }

    #[test]
    fn zero_sized_elements_are_counted_without_being_stored() {
        let allocator = &Allocator::new();
        let mut vector = Vec::new_in(&allocator);

        for _ in 0..1_000 {
            vector.push(());
        }

        assert_eq!(vector.len(), 1_000);
        assert_eq!(vector.pop(), Some(()));
        assert_eq!(vector.len(), 999);

        let elements = vector.into_iter();
        assert_eq!(elements.len(), 999);
        assert_eq!(elements.count(), 999);
    }

    #[test]
    fn an_over_aligned_element_stays_aligned_across_growth() {
        #[derive(Debug, PartialEq, Eq)]
        #[repr(align(64))]
        struct OverAligned(u64);

        let allocator = &Allocator::new();
        let mut vector = Vec::new_in(&allocator);

        for value in 0..64_u64 {
            vector.push(OverAligned(value));
            assert_eq!(vector.as_ptr() as usize % 64, 0, "growth must preserve element alignment");
        }

        assert_eq!(vector.last(), Some(&OverAligned(63)));
    }

    // Only a `usize` wider than the `u32` counters can express such a request.
    #[cfg(target_pointer_width = "64")]
    #[test]
    #[should_panic(expected = "capacity overflow")]
    fn a_capacity_past_the_counter_is_rejected_rather_than_truncated() {
        let allocator = &Allocator::new();
        let _ = Vec::<u8>::with_capacity_in(u32::MAX as usize + 1, &allocator);
    }

    #[test]
    fn vectors_from_one_arena_do_not_disturb_each_other_while_growing() {
        let allocator = &Allocator::new();
        let mut first = Vec::new_in(&allocator);
        let mut second = Vec::new_in(&allocator);

        for value in 0..200_u32 {
            first.push(Moved(value));
            second.push_fast(Moved(value + 1_000));
        }

        assert!(first.iter().map(|element| element.0).eq(0..200));
        assert!(second.iter().map(|element| element.0).eq(1_000..1_200));
    }
}
