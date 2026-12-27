// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_allocator/src/boxed.rs

use std::{
    fmt::{self, Debug, Formatter},
    marker::PhantomData,
    ops::{Deref, DerefMut},
    ptr::NonNull,
};

use crate::GetAllocator;

/// A pointer to an arena-allocated value that does not run [`Drop`].
///
/// Arena values are released in bulk with their [`Allocator`](crate::Allocator).
/// Accepting a value that owns resources outside that arena would leak those
/// resources, so [`Box::new_in`] rejects types that need dropping.
#[repr(transparent)]
pub struct Box<'alloc, T: ?Sized>(NonNull<T>, PhantomData<(&'alloc (), T)>);

// SAFETY: a `Box` has exclusive access to the `T` it points to and grants access
// to nothing else, so it takes the auto traits of the `&'alloc mut T` it stands
// in for. It holds no reference to its arena, so it cannot allocate from that
// arena on another thread, and it never frees, so sending it cannot release arena
// memory there. `'alloc` keeps the arena alive while the `Box` exists.
unsafe impl<T: Send + ?Sized> Send for Box<'_, T> {}

// SAFETY: sharing a `&Box<T>` shares only a `&T`, so `T: Sync` is sufficient.
unsafe impl<T: Sync + ?Sized> Sync for Box<'_, T> {}

impl<T: ?Sized> Box<'_, T> {
    /// Const assertion that `T` is not `Drop`.
    /// Must be referenced in all methods which create a `Box`.
    const ASSERT_T_IS_NOT_DROP: () =
        assert!(!std::mem::needs_drop::<T>(), "Cannot create a Box<T> where T is a Drop type");
}

impl<'alloc, T> Box<'alloc, T> {
    /// Allocate `value` in the arena without attaching per-value drop glue.
    //
    // `#[inline(always)]` because this is a hot path and `Allocator::alloc` is a very small function.
    // We always want it to be inlined.
    #[expect(clippy::inline_always)]
    #[inline(always)]
    pub fn new_in(value: T, allocator: &impl GetAllocator<'alloc>) -> Self {
        const { Self::ASSERT_T_IS_NOT_DROP };

        Self(NonNull::from(allocator.allocator().alloc(value)), PhantomData)
    }
}

impl<T: ?Sized> Box<'_, T> {
    /// Get a [`NonNull`] pointer pointing to the [`Box`]'s contents.
    ///
    /// The pointer is not valid for writes.
    ///
    /// The caller must ensure that the `Box` outlives the pointer this
    /// function returns, or else it will end up dangling.
    //
    // `#[inline(always)]` because this is a no-op
    #[expect(clippy::inline_always)]
    #[inline(always)]
    pub fn as_non_null(boxed: &Self) -> NonNull<T> {
        boxed.0
    }

    /// Consume a [`Box`] and return a [`NonNull`] pointer to its contents.
    //
    // `#[inline(always)]` because this is a no-op
    #[expect(clippy::inline_always, clippy::needless_pass_by_value)]
    #[inline(always)]
    pub fn into_non_null(boxed: Self) -> NonNull<T> {
        boxed.0
    }
}

impl<T: ?Sized> Deref for Box<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        // SAFETY: the pointer came from an arena allocation holding an initialized
        // `T`, `'alloc` keeps that arena alive, and `&self` rules out a live `&mut`.
        unsafe { self.0.as_ref() }
    }
}

impl<T: ?Sized> DerefMut for Box<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: as for `deref`, and `&mut self` gives exclusive access to the `T`.
        unsafe { self.0.as_mut() }
    }
}

impl<T: ?Sized> AsRef<T> for Box<'_, T> {
    #[inline]
    fn as_ref(&self) -> &T {
        self
    }
}

impl<T: ?Sized> AsMut<T> for Box<'_, T> {
    #[inline]
    fn as_mut(&mut self) -> &mut T {
        self
    }
}

impl<T: ?Sized + Debug> Debug for Box<'_, T> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        Debug::fmt(&**self, formatter)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, sync::MutexGuard};

    use robusta_data_structures::types::implements;

    use crate::Allocator;

    use super::Box;

    // A `Box` grants what a `&mut T` does, so it gets the same auto traits.
    // See `unsafe impl Send for Box`.
    #[test]
    fn box_send_sync() {
        assert!(implements!(Box<u32>: Send));
        assert!(implements!(Box<u32>: Sync));

        // `Cell` is `Send` but not `Sync`
        assert!(implements!(Box<Cell<u32>>: Send));
        assert!(implements!(Box<Cell<u32>>: !Sync));
        // `MutexGuard` is `Sync` but not `Send`
        assert!(implements!(Box<MutexGuard<u32>>: !Send));
        assert!(implements!(Box<MutexGuard<u32>>: Sync));
    }

    #[test]
    fn box_deref_mut() {
        let allocator = Allocator::default();
        let allocator = &allocator;
        let mut b = Box::new_in("x", &allocator);
        let b = &mut *b;
        *b = allocator.alloc("v");
        assert_eq!(*b, "v");
    }

    #[test]
    fn box_debug() {
        let allocator = Allocator::default();
        let allocator = &allocator;
        let b = Box::new_in("x", &allocator);
        let b = format!("{b:?}");
        assert_eq!(b, "\"x\"");
    }

    #[test]
    fn lifetime_variance() {
        fn _assert_box_variant_lifetime<'a: 'b, 'b, T>(program: Box<'a, T>) -> Box<'b, T> {
            program
        }
    }
}
