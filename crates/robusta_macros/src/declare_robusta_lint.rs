// Adapted from https://github.com/oxc-project/oxc/blob/f9ed53b1e82cb35a1118de673be637791d60676d/crates/oxc_macros/src/declare_oxc_lint.rs

use convert_case::{Boundary, Case, Converter};
use proc_macro::TokenStream;
use quote::quote;
use syn::{
    Attribute, Error, Expr, ExprLit, Ident, Lit, LitStr, Meta, MetaNameValue, Result, Token, Type,
    braced,
    parse::{Parse, ParseStream},
};

pub struct LintRuleMeta {
    /// The doc comments, kept on the rule's struct.
    attributes: Vec<Attribute>,
    /// The doc comments as one string, a line per comment without its leading space.
    documentation: String,
    name: Ident,
    summary: LitStr,
    category: Ident,
    fix: Expr,
    settings: Option<Type>,
}

impl Parse for LintRuleMeta {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let attributes = input.call(Attribute::parse_outer)?;
        let mut documentation = String::new();
        for attr in &attributes {
            let Some(line) = parse_doc_attr(attr) else {
                return Err(Error::new_spanned(attr, "unexpected attribute"));
            };
            documentation.push_str(line.strip_prefix(' ').unwrap_or(&line));
            documentation.push('\n');
        }

        let name: Ident = input.parse()?;
        let content;
        braced!(content in input);
        let mut summary = None;
        let mut category = None;
        let mut fix = None;
        let mut settings = None;
        let mut keys = Vec::new();

        // Each field is `key: value,`.
        while !content.is_empty() {
            let key: Ident = content.parse()?;
            if keys.contains(&key) {
                return Err(Error::new_spanned(key, "key already specified in rule declaration"));
            }
            content.parse::<Token![:]>()?;
            match key.to_string().as_str() {
                "summary" => summary = Some(content.parse()?),
                "category" => category = Some(content.parse()?),
                "fix" => fix = Some(content.parse()?),
                "settings" => settings = Some(content.parse()?),
                _ => return Err(Error::new_spanned(key, "unexpected key in rule declaration")),
            }
            content.parse::<Token![,]>()?;
            keys.push(key);
        }

        let span = name.span();
        let missing = |key| Error::new(span, format!("missing `{key}` in `declare_robusta_lint!`"));
        Ok(Self {
            attributes,
            documentation,
            name,
            summary: summary.ok_or_else(|| missing("summary"))?,
            category: category.ok_or_else(|| missing("category"))?,
            fix: fix.ok_or_else(|| missing("fix"))?,
            settings,
        })
    }
}

pub fn rule_name_converter() -> Converter {
    Converter::new().remove_boundary(Boundary::LowerDigit).to_case(Case::Kebab)
}

pub fn declare_robusta_lint(metadata: LintRuleMeta) -> TokenStream {
    let LintRuleMeta { attributes, documentation, name, summary, category, fix, settings } =
        metadata;

    let rule_name = rule_name_converter().convert(name.to_string());
    let fields = if let Some(settings) = &settings {
        quote! { { settings: Box<#settings> } }
    } else {
        quote! { ; }
    };
    let config = settings.map(|settings| {
        quote! {
            const HAS_CONFIG: bool = true;

            fn settings_schema(
                generator: &mut ::schemars::SchemaGenerator,
            ) -> Option<::schemars::schema::Schema> {
                Some(generator.subschema_for::<#settings>())
            }
        }
    });

    let output = quote! {
        use crate::RuleMeta;

        #(#attributes)*
        #[derive(Debug, Default, Clone)]
        pub struct #name #fields

        impl RuleMeta for #name {
            const NAME: &'static str = #rule_name;

            const SUMMARY: &'static str = #summary;

            const CATEGORY: crate::RuleCategory = crate::RuleCategory::#category;

            const FIX: crate::RuleFixMeta = #fix;

            fn documentation() -> &'static str {
                #documentation
            }

            #config
        }
    };

    TokenStream::from(output)
}

/// The text of a `#[doc = "..."]` attribute.
fn parse_doc_attr(attr: &Attribute) -> Option<String> {
    match &attr.meta {
        Meta::NameValue(MetaNameValue {
            path,
            value: Expr::Lit(ExprLit { lit: Lit::Str(lit), .. }),
            ..
        }) if path.is_ident("doc") => Some(lit.value()),
        _ => None,
    }
}
