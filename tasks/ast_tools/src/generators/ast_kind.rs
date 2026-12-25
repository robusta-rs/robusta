// Adapted from https://github.com/oxc-project/oxc/blob/732a8e42617296af7aed3b0b374cb76863ac0efc/tasks/ast_tools/src/generators/ast_kind.rs

//! Generator for `AstKind` and `AstType`.

use std::io;

use proc_macro2::TokenStream;
use quote::quote;

use crate::{
    AST_CRATE_PATH,
    output::{Output, output_path},
    schema::{Def, Schema},
    utils::number_lit,
};

use super::{Generator, define_generator};

/// Generator for `AstKind` and `AstType`.
pub struct AstKindGenerator;

define_generator!(AstKindGenerator);

impl Generator for AstKindGenerator {
    /// Set `has_kind` for visited structs with a `NodeId`.
    fn prepare(&self, schema: &mut Schema) {
        let node_id_cell_type_id = schema.type_names.get("Cell<NodeId>").copied();
        for struct_def in schema.structs_mut() {
            struct_def.kind.has_kind = struct_def.visit.has_visitor()
                && struct_def.fields.iter().any(|field| {
                    field.name == "node_id" && Some(field.type_id) == node_id_cell_type_id
                });
        }
    }

    fn generate(&self, schema: &Schema) -> io::Result<Vec<Output>> {
        Ok(vec![Output {
            path: output_path(AST_CRATE_PATH, "ast_kind.rs"),
            tokens: generate(schema),
        }])
    }
}

/// Generate `AstKind` and `AstType`, with their variants in the same order.
fn generate(schema: &Schema) -> TokenStream {
    let mut kind_variants = quote!();
    let mut type_variants = quote!();
    let mut all_types = quote!();
    let mut span_match_arms = quote!();
    let mut address_match_arms = quote!();
    let mut node_id_match_arms = quote!();
    let mut set_node_id_match_arms = quote!();
    let mut ty_match_arms = quote!();
    let mut debug_name_match_arms = quote!();

    let mut count = 0u16;
    for struct_def in schema.structs().filter(|struct_def| struct_def.kind.has_kind) {
        let name = struct_def.name();
        let ident = struct_def.ident();
        let ty = struct_def.ty(schema);

        assert!(u8::try_from(count).is_ok());
        let index = number_lit(count);
        kind_variants.extend(quote!( #ident(&'a #ty) = AstType::#ident as u8, ));
        type_variants.extend(quote!( #ident = #index, ));
        all_types.extend(quote!( Self::#ident, ));
        span_match_arms.extend(quote!( Self::#ident(node) => node.span(), ));
        address_match_arms.extend(quote!( Self::#ident(it) => it.unstable_address(), ));
        node_id_match_arms.extend(quote!( Self::#ident(it) => it.node_id(), ));
        set_node_id_match_arms.extend(quote!( Self::#ident(it) => it.set_node_id(node_id), ));
        ty_match_arms.extend(quote!( Self::#ident(_) => AstType::#ident, ));
        debug_name_match_arms.extend(quote!( Self::#ident(_) => #name, ));
        count += 1;
    }
    let count = number_lit(count);

    quote! {
        use robusta_allocator::{Address, GetAddress, UnstableAddress};
        use robusta_span::{GetSpan, Span};
        use robusta_syntax::node::NodeId;

        ///@@line_break
        use crate::*;

        ///@@line_break
        /// Typed view of concrete AST nodes.
        ///
        /// Dispatch enums such as [`Expression`] have no variant, only their payload nodes.
        #[derive(Debug, Clone, Copy)]
        #[repr(C, u8)]
        pub enum AstKind<'a> {
            #kind_variants
        }

        ///@@line_break
        /// The fieldless discriminant of [`AstKind`]: one dense `u8` value per node
        /// kind, usable as an array index for kind-keyed dispatch tables.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum AstType {
            #type_variants
        }

        ///@@line_break
        impl AstType {
            /// Number of node kinds; discriminants are dense in `0..COUNT`.
            pub const COUNT: usize = #count;

            ///@@line_break
            /// Every node kind, in discriminant order.
            pub const ALL: [Self; Self::COUNT] = [#all_types];
        }

        ///@@line_break
        impl GetSpan for AstKind<'_> {
            fn span(&self) -> Span {
                match self {
                    #span_match_arms
                }
            }
        }

        ///@@line_break
        impl GetAddress for AstKind<'_> {
            /// Get [`Address`] of an [`AstKind`].
            ///@ This boils down to 1 instruction.
            ///@ In all cases, it gets the pointer from the reference in the `AstKind`.
            #[inline]
            fn address(&self) -> Address {
                match *self {
                    #address_match_arms
                }
            }
        }

        ///@@line_break
        impl AstKind<'_> {
            /// Get [`NodeId`] of an [`AstKind`].
            #[inline]
            pub fn node_id(&self) -> NodeId {
                match self {
                    #node_id_match_arms
                }
            }

            ///@@line_break
            /// Set [`NodeId`] of an [`AstKind`].
            #[inline]
            pub fn set_node_id(&self, node_id: NodeId) {
                match self {
                    #set_node_id_match_arms
                }
            }

            ///@@line_break
            /// The fieldless discriminant of this node kind.
            #[inline]
            pub const fn ty(self) -> AstType {
                match self {
                    #ty_match_arms
                }
            }

            ///@@line_break
            /// The concrete variant name, useful when inspecting a traversal.
            #[inline]
            pub const fn debug_name(self) -> &'static str {
                match self {
                    #debug_name_match_arms
                }
            }
        }
    }
}
