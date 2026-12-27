// Directory adapted from https://github.com/oxc-project/oxc/tree/732a8e42617296af7aed3b0b374cb76863ac0efc/crates/oxc_allocator/src/pool

use std::{mem::ManuallyDrop, ops::Deref};

use crate::Allocator;

mod standard;
use standard::StandardAllocatorPool;

/// A thread-safe pool for reusing [`Allocator`] instances to reduce allocation overhead.
pub struct AllocatorPool(StandardAllocatorPool);

impl AllocatorPool {
    /// Create a new [`AllocatorPool`] for use across the specified number of threads.
    pub fn new(thread_count: usize) -> AllocatorPool {
        Self(StandardAllocatorPool::new(thread_count))
    }

    /// Retrieve an [`Allocator`] from the pool, or create a new one if the pool is empty.
    ///
    /// Returns an [`AllocatorGuard`] that gives access to the allocator.
    ///
    /// # Panics
    ///
    /// Panics if the underlying mutex is poisoned.
    pub fn get(&self) -> AllocatorGuard<'_> {
        AllocatorGuard { allocator: ManuallyDrop::new(self.0.get()), pool: self }
    }

    /// Add an [`Allocator`] to the pool.
    ///
    /// The `Allocator` is reset by this method, so it's ready to be re-used.
    ///
    /// # Panics
    ///
    /// Panics if the underlying mutex is poisoned.
    fn add(&self, allocator: Allocator) {
        self.0.add(allocator);
    }
}

/// A guard object representing exclusive access to an [`Allocator`] from the pool.
///
/// On drop, the `Allocator` is reset and returned to the pool.
pub struct AllocatorGuard<'alloc_pool> {
    allocator: ManuallyDrop<Allocator>,
    pool: &'alloc_pool AllocatorPool,
}

impl Deref for AllocatorGuard<'_> {
    type Target = Allocator;

    fn deref(&self) -> &Self::Target {
        &self.allocator
    }
}

impl Drop for AllocatorGuard<'_> {
    /// Return [`Allocator`] back to the pool.
    fn drop(&mut self) {
        // SAFETY: After taking ownership of the `Allocator`, we do not touch the `ManuallyDrop` again
        let allocator = unsafe { ManuallyDrop::take(&mut self.allocator) };
        self.pool.add(allocator);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_returned_allocator_is_empty_and_keeps_its_memory() {
        let pool = AllocatorPool::new(1);
        let capacity = {
            let allocator = pool.get();
            allocator.alloc_str("first file");
            assert!(allocator.used_bytes() > 0);
            allocator.capacity()
        };

        let allocator = pool.get();
        assert_eq!(allocator.used_bytes(), 0);
        assert_eq!(allocator.capacity(), capacity);
    }
}
