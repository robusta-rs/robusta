use convert_case::{Case, Casing};
use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;

use crate::rules::RuleEntry;

/// Generate the `RuleEnum`, its dispatch to each rule, and the `RULES` registry.
pub fn generate_rules_enum(rule_entries: &[RuleEntry<'_>]) -> String {
    let header = quote! {
        #![expect(
            clippy::default_constructed_unit_structs,  // Many rules are unit structs
            clippy::wrong_self_convention,             // from_configuration takes &self
            clippy::missing_errors_doc,                // Generated code
        )]
    };

    let use_statements = generate_use_statements(rule_entries);
    let imports = generate_imports();
    let rule_enum = generate_rule_enum(rule_entries);
    let id_constants = generate_id_constants(rule_entries);
    let rule_enum_impl = generate_rule_enum_impl(rule_entries);
    let trait_impls = generate_trait_impls();
    let rules_static = generate_rules_static(rule_entries);

    let tokens = quote! {
        #header

        #use_statements

        #imports

        #rule_enum

        #id_constants

        #rule_enum_impl

        #trait_impls

        #rules_static
    };

    // Prepend header comment as a string since `quote!` strips comments
    let header_comment =
        "// Auto-generated code, DO NOT EDIT DIRECTLY!\n// To regenerate: `cargo lintgen`\n\n";
    format!("{header_comment}{tokens}")
}

/// Create an identifier from a rule entry for the enum variant name.
/// e.g., `unused_import` -> `UnusedImport`
fn make_enum_ident(rule: &RuleEntry<'_>) -> Ident {
    Ident::new(&rule.rule_struct_name(), Span::call_site())
}

/// Create an identifier for the rule's ID constant.
/// e.g., `unused_import` -> `UNUSED_IMPORT_ID`
fn make_const_ident(rule: &RuleEntry<'_>) -> Ident {
    let name = format!("{}_ID", rule.rule_module_name.to_case(Case::UpperSnake));
    Ident::new(&name, Span::call_site())
}

/// Generate constants for rule IDs as consecutive integer literals.
fn generate_id_constants(rule_entries: &[RuleEntry<'_>]) -> TokenStream {
    let constants = rule_entries.iter().enumerate().map(|(idx, rule)| {
        let const_name = make_const_ident(rule);
        quote! { const #const_name: usize = #idx; }
    });

    quote! { #(#constants)* }
}

fn generate_use_statements(rule_entries: &[RuleEntry<'_>]) -> TokenStream {
    let statements = rule_entries.iter().map(|rule| {
        let rule_module = Ident::new(rule.rule_module_name, Span::call_site());
        let enum_name = make_enum_ident(rule);
        quote! { pub use crate::rules::#rule_module::#enum_name; }
    });

    quote! { #(#statements)* }
}

fn generate_imports() -> TokenStream {
    quote! {
        use crate::{
            context::LintContext,
            rule::{Rule, RuleCategory, RuleFixMeta, RuleInfo, RuleMeta, RuleRunner},
        };
        use robusta_semantic::{AstNode, AstTypesBitset};
    }
}

fn generate_rule_enum(rule_entries: &[RuleEntry<'_>]) -> TokenStream {
    let variants = rule_entries.iter().map(|rule| {
        let enum_name = make_enum_ident(rule);
        quote! { #enum_name(#enum_name) }
    });

    quote! {
        #[derive(Debug, Clone)]
        pub enum RuleEnum {
            #(#variants),*
        }
    }
}

/// Generate one `match` arm per rule, from its variant and struct name.
fn generate_arms(
    rule_entries: &[RuleEntry<'_>],
    arm: impl Fn(&Ident) -> TokenStream,
) -> TokenStream {
    let arms = rule_entries.iter().map(|rule| arm(&make_enum_ident(rule)));
    quote! { #(#arms),* }
}

fn generate_rule_enum_impl(rule_entries: &[RuleEntry<'_>]) -> TokenStream {
    let id_arms = rule_entries.iter().map(|rule| {
        let enum_name = make_enum_ident(rule);
        let const_name = make_const_ident(rule);
        quote! { Self::#enum_name(_) => #const_name }
    });
    let rule_names = generate_arms(rule_entries, |rule| quote! { #rule::NAME });
    let rule_count = rule_entries.len();
    let category_arms =
        generate_arms(rule_entries, |rule| quote! { Self::#rule(_) => #rule::CATEGORY });
    let fix_arms = generate_arms(rule_entries, |rule| quote! { Self::#rule(_) => #rule::FIX });
    let has_config_arms =
        generate_arms(rule_entries, |rule| quote! { Self::#rule(_) => #rule::HAS_CONFIG });
    let documentation_arms =
        generate_arms(rule_entries, |rule| quote! { Self::#rule(_) => #rule::documentation() });
    let schema_arms = generate_arms(
        rule_entries,
        |rule| quote! { Self::#rule(_) => #rule::config_schema(generator) },
    );
    let version_arms =
        generate_arms(rule_entries, |rule| quote! { Self::#rule(_) => #rule::VERSION });
    let info_arms = generate_arms(rule_entries, |rule| quote! { Self::#rule(_) => #rule::INFO });
    let from_configuration_arms = generate_arms(
        rule_entries,
        |rule| quote! { Self::#rule(_) => Ok(Self::#rule(#rule::from_configuration(value)?)) },
    );
    let to_configuration_arms =
        generate_arms(rule_entries, |rule| quote! { Self::#rule(rule) => rule.to_configuration() });
    let run_arms =
        generate_arms(rule_entries, |rule| quote! { Self::#rule(rule) => rule.run(node, context) });
    let types_info_arms =
        generate_arms(rule_entries, |rule| quote! { Self::#rule(rule) => rule.types_info() });

    quote! {
        static RULE_NAMES: [&str; #rule_count] = [#rule_names];

        impl RuleEnum {
            pub fn id(&self) -> usize {
                match self {
                    #(#id_arms),*
                }
            }

            pub fn name(&self) -> &'static str {
                RULE_NAMES[self.id()]
            }

            pub fn category(&self) -> RuleCategory {
                match self { #category_arms }
            }

            /// This [`Rule`]'s auto-fix capabilities.
            pub fn fix(&self) -> RuleFixMeta {
                match self { #fix_arms }
            }

            /// Whether this rule takes settings.
            pub fn has_config(&self) -> bool {
                match self { #has_config_arms }
            }

            pub fn documentation(&self) -> &'static str {
                match self { #documentation_arms }
            }

            pub fn schema(
                &self,
                generator: &mut schemars::SchemaGenerator,
            ) -> Option<schemars::schema::Schema> {
                match self { #schema_arms }
            }

            /// The version of Robusta in which this rule was first available.
            pub fn version(&self) -> &'static str {
                match self { #version_arms }
            }

            /// Additional information about this rule.
            pub fn info(&self) -> RuleInfo {
                match self { #info_arms }
            }

            /// One-sentence, user-facing description of what this rule reports.
            pub fn short_description(&self) -> &'static str {
                self.info().short_description
            }

            pub fn from_configuration(
                &self,
                value: serde_json::Value,
            ) -> Result<Self, serde_json::Error> {
                match self { #from_configuration_arms }
            }

            pub fn to_configuration(&self) -> Option<serde_json::Value> {
                match self { #to_configuration_arms }
            }

            // The dispatch `match` has one arm per rule. Keep it out of line, so it is emitted
            // once rather than in both monomorphizations of the dispatch loop.
            #[inline(never)]
            pub(crate) fn run(
                &self,
                node: &AstNode<'_>,
                context: &LintContext<'_, '_>,
            ) {
                match self { #run_arms }
            }

            pub fn types_info(&self) -> Option<&'static AstTypesBitset> {
                match self { #types_info_arms }
            }
        }
    }
}

/// Rules are equal when they are the same rule, whatever their settings.
fn generate_trait_impls() -> TokenStream {
    quote! {
        impl PartialEq for RuleEnum {
            fn eq(&self, other: &Self) -> bool {
                self.id() == other.id()
            }
        }

        impl Eq for RuleEnum {}
    }
}

fn generate_rules_static(rule_entries: &[RuleEntry<'_>]) -> TokenStream {
    let entries = rule_entries.iter().map(|rule| {
        let enum_name = make_enum_ident(rule);
        quote! { RuleEnum::#enum_name(#enum_name::default()) }
    });

    quote! {
        pub static RULES: std::sync::LazyLock<Vec<RuleEnum>> = std::sync::LazyLock::new(|| vec![
            #(#entries),*
        ]);
    }
}
