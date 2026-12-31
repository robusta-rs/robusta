use convert_case::{Boundary, Case, Converter};
use proc_macro::TokenStream;
use quote::quote;
use syn::{
    Attribute, Error, Expr, Ident, LitStr, Meta, Path, Result, Token,
    parse::{Parse, ParseStream, Parser},
    punctuated::Punctuated,
};

pub struct LintRuleMeta {
    name: Ident,
    /// The path of the rule's category
    category: proc_macro2::TokenStream,
    /// Describes what auto-fixing capabilities the rule has
    fix: Option<proc_macro2::TokenStream>,
    documentation: String,
    /// Rule configuration
    /// This is the path to a type implementing `schemars::JsonSchema`
    config: Option<Path>,
    /// The version of Robusta in which this rule was first available.
    version: LitStr,
    /// A short, one-line summary of what the rule does.
    short_description: LitStr,
}

impl Parse for LintRuleMeta {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut documentation = String::new();
        let mut backtick_fences_count: usize = 0;

        for attr in input.call(Attribute::parse_outer)? {
            let Some(value) = parse_doc_attr(&attr)? else {
                return Err(Error::new_spanned(attr, "unexpected attribute"));
            };
            let line = value.strip_prefix(' ').unwrap_or(&value);
            documentation.push_str(line);
            documentation.push('\n');

            // Count occurrences of "```" to ensure the markdown code blocks are closed properly.
            backtick_fences_count += line.matches("```").count();
        }

        let struct_name: Ident = input.parse()?;
        input.parse::<Token!(,)>()?;
        let category = parse_category(&input.parse()?)?;

        // Parse the fix capabilities if they are specified. They will otherwise be excluded from
        // the RuleMeta impl, falling back on default set by RuleMeta itself.
        let mut fix = None;
        let mut config = None;
        let mut version = None;
        let mut short_description = None;

        // Remaining options are `key = value` pairs or a standalone fix kind.
        while input.peek(Token!(,)) {
            input.parse::<Token!(,)>()?;
            if input.is_empty() {
                break;
            }
            let key: Ident = input.parse()?;
            match key.to_string().as_str() {
                // config = path::to::StructImplementingJsonSchemaTrait
                "config" => {
                    input.parse::<Token!(=)>()?;
                    config.replace(input.parse()?);
                }
                // version = "x.y.z" or version = "next"
                "version" => {
                    input.parse::<Token!(=)>()?;
                    version.replace(input.parse()?);
                }
                // short_description = "One-line summary."
                "short_description" => {
                    input.parse::<Token!(=)>()?;
                    short_description.replace(input.parse()?);
                }
                _ => {
                    if input.peek(Token!(=)) {
                        return Err(Error::new_spanned(key, "unexpected key in rule declaration"));
                    }
                    if fix.is_some() {
                        return Err(Error::new_spanned(key, "fix capabilities already specified"));
                    }
                    fix.replace(parse_fix(&key)?);
                }
            }
        }

        let remaining = input.parse::<proc_macro2::TokenStream>()?;
        if !remaining.is_empty() {
            return Err(Error::new_spanned(
                remaining,
                "unexpected tokens in rule declaration, missing a comma?",
            ));
        }

        let Some(version) = version else {
            return Err(Error::new(
                struct_name.span(),
                "missing `version = \"x.y.z\"` or `version = \"next\"` in `declare_robusta_lint!`",
            ));
        };
        let Some(short_description) = short_description else {
            return Err(Error::new(
                struct_name.span(),
                "missing `short_description = \"...\"` in `declare_robusta_lint!`",
            ));
        };

        // Validate that any markdown fenced code blocks (```) in rule docs are properly closed.
        // If the total number of fences found is odd, a block was not closed.
        if !backtick_fences_count.is_multiple_of(2) {
            return Err(Error::new(
                struct_name.span(),
                "unclosed markdown code block in documentation, please close all ``` fences",
            ));
        }
        if documentation.is_empty() {
            return Err(Error::new(
                struct_name.span(),
                "rule documentation must be specified via doc comments",
            ));
        }

        Ok(Self {
            name: struct_name,
            category,
            fix,
            documentation,
            config,
            version,
            short_description,
        })
    }
}

pub fn rule_name_converter() -> Converter {
    Converter::new().remove_boundary(Boundary::LowerDigit).to_case(Case::Kebab)
}

pub fn declare_robusta_lint(metadata: LintRuleMeta) -> TokenStream {
    let LintRuleMeta { name, category, fix, documentation, config, version, short_description } =
        metadata;

    let canonical_name = rule_name_converter().convert(name.to_string());
    let fix = fix.map(|fix| {
        quote! {
            const FIX: RuleFixMeta = #fix;
        }
    });
    let config = config.map(|config| {
        quote! {
            const HAS_CONFIG: bool = true;

            fn config_schema(generator: &mut schemars::SchemaGenerator) -> Option<schemars::schema::Schema> {
                Some(generator.subschema_for::<#config>())
            }
        }
    });

    let output = quote! {
        use crate::{rule::{RuleCategory, RuleMeta, RuleInfo, RuleFixMeta}, fixer::FixKind};

        impl RuleMeta for #name {
            const NAME: &'static str = #canonical_name;

            const CATEGORY: RuleCategory = #category;

            #fix

            fn documentation() -> &'static str {
                #documentation
            }

            #config

            const VERSION: &'static str = #version;

            const INFO: RuleInfo = RuleInfo {
                short_description: #short_description,
            };
        }
    };

    TokenStream::from(output)
}

fn parse_doc_attr(attr: &Attribute) -> Result<Option<String>> {
    if let Meta::NameValue(name_value) = &attr.meta {
        if !name_value.path.is_ident("doc") {
            return Ok(None);
        }

        match &name_value.value {
            Expr::Lit(expr_lit) => {
                if let syn::Lit::Str(lit) = &expr_lit.lit {
                    return Ok(Some(lit.value()));
                }
            }
            Expr::Macro(expr_macro) if expr_macro.mac.path.is_ident("concat") => {
                let literals = Punctuated::<LitStr, Token![,]>::parse_terminated
                    .parse2(expr_macro.mac.tokens.clone())?;
                return Ok(Some(literals.iter().map(LitStr::value).collect()));
            }
            _ => {}
        }
    }
    Ok(None)
}

fn parse_category(category: &Ident) -> Result<proc_macro2::TokenStream> {
    Ok(match category.to_string().as_str() {
        "correctness" => quote! { RuleCategory::Correctness },
        "suspicious" => quote! { RuleCategory::Suspicious },
        "pedantic" => quote! { RuleCategory::Pedantic },
        "style" => quote! { RuleCategory::Style },
        _ => return Err(Error::new_spanned(category, "invalid rule category")),
    })
}

fn parse_fix(fix: &Ident) -> Result<proc_macro2::TokenStream> {
    let name = fix.to_string();
    if name == "none" {
        return Ok(quote! { RuleFixMeta::None });
    }

    let conditional_kind = name.strip_prefix("conditional_");
    let fix_kind = match conditional_kind.unwrap_or(&name) {
        "fix" => quote! { FixKind::SAFE_FIX },
        "unsafe_fix" => quote! { FixKind::UNSAFE_FIX },
        "safe_fix_or_unsafe_fix" => quote! { FixKind::ALL },
        _ => {
            return Err(Error::new_spanned(
                fix,
                "invalid fix capabilities. Valid capabilities are none, or [conditional_?][fix|unsafe_fix|safe_fix_or_unsafe_fix].",
            ));
        }
    };

    Ok(if conditional_kind.is_some() {
        quote! { RuleFixMeta::Conditional(#fix_kind) }
    } else {
        quote! { RuleFixMeta::Fixable(#fix_kind) }
    })
}
