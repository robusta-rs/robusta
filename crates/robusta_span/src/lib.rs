// Directory adapted from https://github.com/oxc-project/oxc/tree/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_span/src
//! Source spans and related helpers for robusta.
//!
//! A [`Span`] is a byte range into the original source text. Line and column
//! positions are derived when rendering diagnostics.

mod cmp;
mod edit_distance;
mod labeled_span;
mod span;

pub use cmp::ContentEq;
pub use edit_distance::{best_match, min_edit_distance};
pub use labeled_span::LabeledSpan;
pub use span::{GetSpan, Span};
