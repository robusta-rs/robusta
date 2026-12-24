// Adapted from https://github.com/oxc-project/oxc/blob/0e6498f7e218420153910074d5a55bbef7c1c1d4/tasks/ast_tools/src/generators/formatter/ast_nodes.rs

use std::io;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use crate::{
    generators::{Generator, define_generator},
    output::Output,
    schema::{Def, EnumDef, FieldDef, Schema, StructDef, StructOrEnum, TypeDef},
};

use super::{
    FORMATTER_GENERATED_PATH, check_choice_payloads, enum_pattern, node, payload, unboxed,
};

/// Nodes whose last child has `following_span_start = 0`, so its trailing comments stay with it
/// rather than leading a following sibling outside the node. A switch rule's body is its last
/// statement, as a switch case's last statement is.
const AST_NODE_WITHOUT_FOLLOWING_NODE_LIST: &[&str] =
    &["FormalParameters", "RecordHeader", "SwitchRule"];

/// Variants of `Statement` whose last child still leaves comments to their next sibling, because
/// each is also a member of a type body.
const AST_NODE_WITH_FOLLOWING_NODE_LIST: &[&str] =
    &["ClassDeclaration", "InterfaceDeclaration", "EnumDeclaration", "RecordDeclaration"];

/// Generator for the formatter's `AstNode` views.
pub struct FormatterAstNodesGenerator;

define_generator!(FormatterAstNodesGenerator);

impl Generator for FormatterAstNodesGenerator {
    fn generate(&self, schema: &Schema) -> io::Result<Vec<Output>> {
        check_choice_payloads(schema)?;
        let path = format!("{FORMATTER_GENERATED_PATH}/ast_nodes.rs");
        Ok(vec![Output { path, tokens: generate(schema) }])
    }
}

pub(super) fn generate(schema: &Schema) -> TokenStream {
    let nodes = schema.structs().filter(|item| item.kind.has_kind).collect::<Vec<_>>();
    let idents = nodes.iter().map(|item| item.ident()).collect::<Vec<_>>();
    let names = nodes.iter().map(|item| item.name());
    let tys = nodes.iter().map(|item| item.ty(schema)).collect::<Vec<_>>();
    let impls = schema.visited().map(|item| match item {
        StructOrEnum::Struct(struct_def) => generate_struct_impl(struct_def, schema),
        StructOrEnum::Enum(enum_def) => generate_enum_impl(enum_def, schema),
    });

    quote! {
        use robusta_allocator::Vec;
        use robusta_ast::*;
        use robusta_span::{GetSpan, Span};
        use crate::ast_nodes::AstNode;

        ///@@line_break
        #[derive(Clone, Copy)]
        pub enum AstNodes<'parent, 'a> {
            Dummy,
            #( #idents(&'parent AstNode<'parent, 'a, #tys>), )*
        }

        impl<'parent, 'a> AstNodes<'parent, 'a> {
            pub fn span(&self) -> Span {
                match self {
                    Self::Dummy => panic!("root has no parent"),
                    #( Self::#idents(node) => node.span(), )*
                }
            }
            pub fn parent(&self) -> &AstNodes<'parent, 'a> {
                match self {
                    Self::Dummy => panic!("root has no parent"),
                    #( Self::#idents(node) => node.parent(), )*
                }
            }
            pub fn debug_name(&self) -> &'static str {
                match self {
                    Self::Dummy => "Dummy",
                    #( Self::#idents(_) => #names, )*
                }
            }
        }

        #[derive(Clone, Copy, Debug)]
        pub enum AstNodeKind<'parent, 'a> {
            #( #idents(AstNode<'parent, 'a, #tys>), )*
        }

        impl<'a> AstNodeKind<'_, 'a> {
            pub fn as_ast_nodes(&self) -> AstNodes<'_, 'a> {
                match self {
                    #( Self::#idents(node) => AstNodes::#idents(node), )*
                }
            }
        }

        impl GetSpan for AstNodeKind<'_, '_> {
            fn span(&self) -> Span {
                match self {
                    #( Self::#idents(node) => node.span(), )*
                }
            }
        }

        #(#impls)*
    }
}

fn generate_struct_impl(struct_def: &StructDef, schema: &Schema) -> TokenStream {
    let has_kind = struct_def.kind.has_kind;
    let as_ast_nodes = has_kind.then(|| {
        let ident = struct_def.ident();
        quote! {
            pub fn as_ast_nodes(&self) -> AstNodes<'_, 'a> {
                AstNodes::#ident(self)
            }
        }
    });
    let accessors = struct_def
        .fields
        .iter()
        .enumerate()
        .filter(|(_, field)| {
            field.name != "span" && field.type_def(schema).contains_visited(schema)
        })
        .map(|(index, field)| {
            field_accessor(struct_def, field, &struct_def.fields[index + 1..], schema)
        });
    let names_ast_lifetime = has_kind
        || struct_def.has_lifetime(schema)
        || struct_def.visited_fields(schema).next().is_some();
    let (generics, ast_lifetime) =
        if names_ast_lifetime { (quote!( <'a> ), quote!('a)) } else { (quote!(), quote!('_)) };
    let ty = struct_def.ty(schema);
    quote! {
        impl #generics AstNode<'_, #ast_lifetime, #ty> {
            #as_ast_nodes
            #(#accessors)*
        }
    }
}

fn generate_enum_impl(enum_def: &EnumDef, schema: &Schema) -> TokenStream {
    let as_kind = resolves_to_kind(enum_def, schema).then(|| as_kind_method(enum_def, schema));
    let variants = as_variant_methods(enum_def, schema);
    let inherits = enum_def.all_inherits(schema).map(|inherited| {
        let method = format_ident!("as_{}", inherited.snake_name());
        let ty = inherited.ty(schema);
        quote! {
            pub fn #method(&self) -> Option<AstNode<'parent, 'a, #ty>> {
                self.inner.#method().map(|inner| AstNode {
                    inner,
                    parent: self.parent,
                    following_span_start: self.following_span_start,
                })
            }
        }
    });
    let ty = enum_def.ty(schema);
    quote! {
        impl<'parent, 'a> AstNode<'parent, 'a, #ty> {
            #as_kind
            #variants
            #(#inherits)*
        }
    }
}

/// Generate the method that resolves a choice to the node its variant holds.
fn as_kind_method(enum_def: &EnumDef, schema: &Schema) -> TokenStream {
    let match_arms = enum_def.all_variants(schema).map(|variant| {
        let pattern = enum_pattern(enum_def, variant);
        let (ty, inner) = payload(variant, schema);
        let kind = node(ty).expect("kind payload").ident();
        quote! {
            #pattern => AstNodeKind::#kind(AstNode {
                inner: #inner,
                parent: self.parent,
                following_span_start: self.following_span_start,
            }),
        }
    });
    quote! {
        pub fn as_kind(&self) -> AstNodeKind<'parent, 'a> {
            match self.inner {
                #(#match_arms)*
            }
        }
    }
}

/// Generate the methods that return what each variant holds.
fn as_variant_methods(enum_def: &EnumDef, schema: &Schema) -> TokenStream {
    let enum_ident = enum_def.ident();
    let variants = enum_def.all_variants(schema).collect::<Vec<_>>();
    let methods = variants.iter().enumerate().map(|(index, variant)| {
        // Clippy asks for a named pattern where only one variant is left.
        let fallback = if variants.len() == 2 {
            let other = variants[1 - index].ident();
            quote!( #enum_ident::#other(..) )
        } else {
            quote!(_)
        };
        let method = format_ident!("as_{}", variant.snake_name());
        let pattern = enum_pattern(enum_def, variant);
        let (ty, inner) = payload(variant, schema);
        let ty = ty.ty(schema);
        quote! {
            pub fn #method(&self) -> Option<AstNode<'parent, 'a, #ty>> {
                match self.inner {
                    #pattern => Some(AstNode {
                        inner: #inner,
                        parent: self.parent,
                        following_span_start: self.following_span_start,
                    }),
                    #fallback => None
                }
            }
        }
    });
    quote!( #(#methods)* )
}

fn has_kind(item: StructOrEnum<'_>) -> bool {
    matches!(item, StructOrEnum::Struct(item) if item.kind.has_kind)
}

/// Whether every variant holds a node with a kind.
fn resolves_to_kind(item: &EnumDef, schema: &Schema) -> bool {
    item.all_variants(schema).all(|variant| node(payload(variant, schema).0).is_some_and(has_kind))
}

fn field_accessor(
    item: &StructDef,
    field: &FieldDef,
    following_fields: &[FieldDef],
    schema: &Schema,
) -> TokenStream {
    let name = field.ident();
    let parent = if item.kind.has_kind { quote!(self.as_ast_nodes()) } else { quote!(self.parent) };
    let following_span_start = following_span_start(item, following_fields, schema);

    let mut ty = field.type_def(schema);
    let is_optional = ty.is_option();
    if let TypeDef::Option(option_def) = ty {
        ty = option_def.inner_type(schema);
    }
    let value = if is_optional { quote!(inner) } else { quote!( &self.inner.#name ) };
    let value = if ty.is_box() { quote!( (#value).as_ref() ) } else { value };
    let ty = unboxed(ty, schema).ty(schema);
    let child = quote! {
        AstNode { inner: #value, parent: #parent, following_span_start: #following_span_start }
    };

    if is_optional {
        quote! {
            pub fn #name(&self) -> Option<AstNode<'_, 'a, #ty>> {
                self.inner.#name.as_ref().map(|inner| #child)
            }
        }
    } else {
        quote! {
            pub fn #name(&self) -> AstNode<'_, 'a, #ty> {
                #child
            }
        }
    }
}

/// Get the expression for where the next sibling of a field starts.
fn following_span_start(
    item: &StructDef,
    following_fields: &[FieldDef],
    schema: &Schema,
) -> TokenStream {
    let mut optional = Vec::new();
    let mut fallback = if has_no_following_node(item, schema) {
        quote!(0)
    } else {
        quote!(self.following_span_start)
    };
    for next in following_fields {
        let name = next.ident();
        match following_start(next.type_def(schema), &quote!( self.inner.#name ), schema) {
            Some(FollowingStart::Direct(start)) => {
                fallback = start;
                break;
            }
            Some(start @ FollowingStart::Optional { .. }) => optional.push(start),
            None => {}
        }
    }
    match optional.as_slice() {
        [] => fallback,
        [start] => start.with_fallback(&fallback),
        [first, rest @ ..] => {
            let first = first.as_option();
            let rest = rest.iter().map(FollowingStart::as_option);
            quote!( #first #(.or_else(|| #rest))* .unwrap_or(#fallback) )
        }
    }
}

enum FollowingStart {
    Direct(TokenStream),
    Optional { value: TokenStream, inner: Box<Self> },
}

impl FollowingStart {
    fn as_option(&self) -> TokenStream {
        let Self::Optional { value, inner } = self else { unreachable!() };
        match inner.as_ref() {
            Self::Direct(expression) => quote!( #value.map(|it| #expression) ),
            inner @ Self::Optional { .. } => {
                let inner = inner.as_option();
                quote!( #value.and_then(|it| #inner) )
            }
        }
    }

    fn with_fallback(&self, fallback: &TokenStream) -> TokenStream {
        let Self::Optional { value, inner } = self else { unreachable!() };
        match inner.as_ref() {
            Self::Direct(expression) => quote!( #value.map_or(#fallback, |it| #expression) ),
            Self::Optional { .. } => {
                let option = self.as_option();
                quote!( #option.unwrap_or(#fallback) )
            }
        }
    }
}

fn following_start(ty: &TypeDef, value: &TokenStream, schema: &Schema) -> Option<FollowingStart> {
    let optional = |inner: &TypeDef, value: TokenStream| {
        following_start(inner, &quote!(it), schema)
            .map(|inner| FollowingStart::Optional { value, inner: Box::new(inner) })
    };
    match ty {
        TypeDef::Option(option_def) => {
            optional(option_def.inner_type(schema), quote!( #value.as_ref() ))
        }
        TypeDef::Vec(vec_def) => optional(vec_def.inner_type(schema), quote!( #value.first() )),
        TypeDef::Box(box_def) => following_start(box_def.inner_type(schema), value, schema),
        ty => node(ty)
            .filter(|item| has_span(*item))
            .map(|_| FollowingStart::Direct(quote!( #value.span().start ))),
    }
}

pub(super) fn has_span(item: StructOrEnum<'_>) -> bool {
    item.generates_derive("GetSpan")
}

/// Whether `item` is a statement or listed in `AST_NODE_WITHOUT_FOLLOWING_NODE_LIST`, whose last
/// child keeps the comments up to the node's end instead of leaving them to its next sibling.
fn has_no_following_node(item: &StructDef, schema: &Schema) -> bool {
    if AST_NODE_WITHOUT_FOLLOWING_NODE_LIST.contains(&item.name.as_str()) {
        return true;
    }
    if AST_NODE_WITH_FOLLOWING_NODE_LIST.contains(&item.name.as_str()) {
        return false;
    }
    let statements = schema.type_by_name("Statement").as_enum().expect("a choice");
    statements.all_variants(schema).any(|variant| {
        node(payload(variant, schema).0).is_some_and(|node| node.name() == item.name)
    })
}
