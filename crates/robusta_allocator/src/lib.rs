//! # Robusta Memory Allocator
//!
//! Robusta uses a bump-based memory arena for faster AST allocations.
//!
//! This crate contains an [`Allocator`] for creating such arenas, as well as ports of data types
//! from `std` adapted to use this arena:
//!
//! * [`Box`]
//! * [`Vec`]
//! * [`HashMap`]
//!
//! ## Features
//!
//! * `pool` - Enables `AllocatorPool`.
//!
//! * `track_allocations` - Count allocations and reallocations.
//!   For internal use only, in `tasks/track_memory_allocations`.
//!
//! * `disable_track_allocations` - Disables `track_allocations` feature.
//!   Purpose is to prevent `--all-features` enabling allocation tracking.
//!
//! * `testing` - Exposes the `arena` module to this crate's own integration tests.

mod accessor;
mod address;
mod alloc;
mod allocator;
mod allocator_api2;
mod boxed;
mod convert;
pub mod hash_map;
#[cfg(feature = "pool")]
mod pool;
mod string_builder;
mod take_in;
#[cfg(all(feature = "track_allocations", not(feature = "disable_track_allocations")))]
mod tracking;
mod vec;
mod vec2;

// Only expose `arena` module for integration tests
#[cfg(not(feature = "testing"))]
mod arena;
#[cfg(feature = "testing")]
pub mod arena;

pub use accessor::GetAllocator;
pub use address::{Address, GetAddress, UnstableAddress};
pub use allocator::Allocator;
pub use boxed::Box;
pub use convert::{FromIn, IntoIn};
pub use hash_map::HashMap;
#[cfg(feature = "pool")]
pub use pool::*;
pub use string_builder::StringBuilder;
pub use take_in::{Dummy, TakeIn};
pub use vec::Vec;

#[cfg(test)]
mod tests {
    use super::*;

    struct Node<'alloc> {
        children: Vec<'alloc, Node<'alloc>>,
        child: Option<Box<'alloc, Node<'alloc>>>,
    }

    #[test]
    fn arena_containers_do_not_attach_recursive_drop_glue() {
        assert!(!std::mem::needs_drop::<Vec<'_, Node<'_>>>());
        assert!(!std::mem::needs_drop::<Box<'_, Node<'_>>>());
        assert!(!std::mem::needs_drop::<HashMap<'_, u32, Node<'_>>>());

        let allocator = &Allocator::new();
        let mut children = Vec::new_in(&allocator);
        children.push(Node { children: Vec::new_in(&allocator), child: None });
        let node = Box::new_in(Node { children, child: None }, &allocator);

        assert_eq!(node.children.len(), 1);
        assert!(node.child.is_none());
    }
}
