// Adapted from https://github.com/oxc-project/oxc/blob/732a8e42617296af7aed3b0b374cb76863ac0efc/tasks/ast_tools/src/utils.rs

use convert_case::{Case, Casing};
use indexmap::IndexSet;
use phf_codegen::Map as PhfMapGen;
use proc_macro2::{Span, TokenStream};
use quote::quote;
use rustc_hash::FxBuildHasher;
use syn::{Expr, LitInt, parse_str};

pub type FxIndexSet<K> = IndexSet<K, FxBuildHasher>;

/// Convert integer to [`LitInt`].
///
/// This prints without a `usize` postfix. i.e. `123` not `123usize`.
///
/// [`LitInt`]: struct@LitInt
pub fn number_lit<N: Into<u64>>(n: N) -> LitInt {
    LitInt::new(&n.into().to_string(), Span::call_site())
}

/// Convert type name to snake case.
///
/// e.g. `ExpressionStatement` -> `expression_statement`.
///
/// Fixup `convert_case`'s output which inserts underscores between letters and digits.
/// e.g. `v_8_intrinsic_expression` -> `v8_intrinsic_expression`.
#[must_use]
pub fn snake_case(s: &str) -> String {
    let s = s.to_case(Case::Snake);
    let bytes = s.as_bytes();
    let mut result = String::with_capacity(s.len());
    for (i, &byte) in bytes.iter().enumerate() {
        // Skip underscores between a letter and a digit
        if byte == b'_'
            && i > 0
            && i + 1 < bytes.len()
            && bytes[i - 1].is_ascii_alphabetic()
            && bytes[i + 1].is_ascii_digit()
        {
            continue;
        }
        result.push(byte as char);
    }
    result
}

/// Get the plural of a type name.
///
/// e.g. `CatchClause` -> `CatchClauses`.
#[must_use]
pub fn pluralize(name: &str) -> String {
    match name.as_bytes().last() {
        Some(b's') => format!("{name}es"),
        Some(b'y') => format!("{}ies", &name[..name.len() - 1]),
        _ => format!("{name}s"),
    }
}

/// Get the indefinite article for a type name, by the sound its first letter makes.
#[must_use]
pub fn article_for(word: &str) -> &'static str {
    match word.as_bytes().first().map(u8::to_ascii_uppercase) {
        Some(b'A' | b'E' | b'I' | b'O') => "an",
        _ => "a",
    }
}

/// Generate a `phf::Map` from string keys to values.
pub fn generate_phf_map<'e>(entries: impl Iterator<Item = (&'e str, TokenStream)>) -> TokenStream {
    let mut map = PhfMapGen::new();

    for (entry_name, tokens) in entries {
        map.entry(entry_name, tokens.to_string());
    }

    let map =
        parse_str::<Expr>(&map.build().to_string()).expect("phf_codegen prints an expression");
    quote!( #map )
}
