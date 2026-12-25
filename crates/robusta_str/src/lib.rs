// Directory adapted from https://github.com/oxc-project/oxc/tree/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_str/src

//! String types for robusta.
//!
//! This crate provides [`Ident`], a UTF-8 identifier with a precomputed hash,
//! the [`IdentBuildHasher`] that maps keyed by it use, and the
//! [`ArenaIdentHashMap`] built on both.

mod ident;
mod ident_hasher;

pub use ident::{ArenaIdentHashMap, Ident};
pub use ident_hasher::{IdentBuildHasher, IdentHasher};
