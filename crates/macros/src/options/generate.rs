//! Code generation for the Options derive macro.

use super::docs::field_default_to_string;
use super::parse::{ParsedField, StructOptions};
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use std::iter;
use syn::Ident;

/// Generate field definitions for the partial struct.
pub fn generate_partial_fields(fields: &[ParsedField]) -> TokenStream2 {
    let field_defs = fields.iter().map(|f| {
        let ident = &f.ident;
        let doc_attrs = &f.doc_attrs;
        let default_doc_attr = field_default_to_string(f).map(|d| {
            let doc = format!(" Default: `{d}`");
            quote! { #[doc = ""] #[doc = #doc] }
        });
        let partial_type = get_partial_type(f);
        let arg_attr = generate_arg_attr(f);
        let serde_attr = generate_serde_attr(f);
        let file_field = generate_file_field(f);
        quote! {
            #(#doc_attrs)*
            #default_doc_attr
            #arg_attr
            #serde_attr
            pub #ident: #partial_type,
            #file_field
        }
    });
    quote! { #(#field_defs)* }
}

/// Generate the `<field>_file` partial field for a field marked `#[options(file)]`.
fn generate_file_field(f: &ParsedField) -> Option<TokenStream2> {
    let file_ident = f.get_file_ident()?;
    let flag = file_ident.to_string().replace('_', "-");
    let summary = format!(" Path to a file containing `{}`.", f.ident);
    Some(quote! {
        #[doc = #summary]
        #[arg(long = #flag)]
        #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        pub #file_ident: Option<::std::path::PathBuf>,
    })
}

/// Partial-struct type for a field.
///
/// - Returns `Option<T>` for non-Option fields
/// - Returns the original type for `Option<T>` fields
fn get_partial_type(f: &ParsedField) -> TokenStream2 {
    if f.is_option {
        let ty = &f.ty;
        quote! { #ty }
    } else {
        let ty = &f.ty;
        quote! { Option<#ty> }
    }
}

/// Generate the clap `#[arg(...)]` attribute for a field.
///
/// Bool fields use `num_args = 0..=1` with `default_missing_value = "true"`. This keeps
/// the field as `None` when absent from the CLI, preserving the config file merge:
///
/// - Flag absent → `None` (config file value applied during merge)
/// - `--flag` → `Some(true)` (via `default_missing_value`)
/// - `--flag true` → `Some(true)` (explicit value)
/// - `--flag false` → `Some(false)` (explicit override)
///
/// Other fields use forwarded attributes or default `long` argument.
fn generate_arg_attr(f: &ParsedField) -> TokenStream2 {
    let ident_str = f.ident.to_string().replace('_', "-");
    if f.is_bool {
        quote! {
            #[arg(long = #ident_str, num_args = 0..=1, default_missing_value = "true")]
        }
    } else if !f.arg_attrs.is_empty() {
        let attrs = &f.arg_attrs;
        quote! { #(#attrs)* }
    } else {
        quote! {
            #[arg(long = #ident_str)]
        }
    }
}

/// Generate the serde attribute, forwarding user attributes or using default `skip_serializing_if`.
fn generate_serde_attr(f: &ParsedField) -> TokenStream2 {
    if f.serde_attrs.is_empty() {
        quote! {
            #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
        }
    } else {
        let attrs = &f.serde_attrs;
        quote! { #(#attrs)* }
    }
}

/// Generate the `merge` method for [`OptionsPartialContract`].
pub fn generate_merge_impl(fields: &[ParsedField]) -> TokenStream2 {
    let merge_stmts = fields
        .iter()
        .flat_map(|f| iter::once(f.ident.clone()).chain(f.get_file_ident()))
        .map(|ident| {
            quote! {
                if self.#ident.is_none() {
                    self.#ident = other.#ident;
                }
            }
        });
    quote! {
        fn merge(&mut self, other: Self) {
            #(#merge_stmts)*
        }
    }
}

/// Generated resolve implementation split into inherent and trait parts.
pub struct ResolveImpl {
    /// Inherent impl block with `resolve_internal` method.
    pub inherent: TokenStream2,
    /// Trait methods that delegate to `resolve_internal`.
    pub trait_methods: TokenStream2,
}

/// Generate `resolve` and `resolve_without_validation` methods for [`OptionsPartialContract`].
pub fn generate_resolve_impl(
    struct_name: &Ident,
    partial_name: &Ident,
    fields: &[ParsedField],
    _struct_opts: &StructOptions,
) -> ResolveImpl {
    let has_default_fn = fields.iter().any(|f| f.default_fn.is_some());
    let has_file = fields.iter().any(|f| f.is_file);
    let field_bindings = fields.iter().map(generate_field_binding);
    let required_checks = generate_required_checks(fields);
    let field_inits = fields.iter().map(generate_field_init);
    let self_param = if has_default_fn || has_file {
        quote! { mut self }
    } else {
        quote! { self }
    };
    let defaults_binding = if has_default_fn {
        quote! { let defaults = self.clone(); }
    } else {
        quote! {}
    };
    let resolve_file_secrets_method = generate_resolve_file_secrets_method(fields);
    let resolve_file_secrets_call = if has_file {
        quote! {
            let file_secret_issues = self.resolve_file_secrets();
            if validate {
                for issue in file_secret_issues {
                    validator.push(issue);
                }
            }
        }
    } else {
        quote! {}
    };
    let inherent = quote! {
        impl #partial_name {
            #resolve_file_secrets_method

            fn resolve_internal(#self_param, validate: bool) -> ::std::result::Result<#struct_name, ::std::vec::Vec<::caesura_options::OptionIssue>> {
                let mut validator = ::caesura_options::OptionsValidator::new();
                #resolve_file_secrets_call
                #defaults_binding
                #(#field_bindings)*
                #required_checks
                let resolved = #struct_name { #(#field_inits),* };
                if validate {
                    resolved.validate(&mut validator);
                }
                let issues = validator.into_issues();
                if issues.is_empty() {
                    ::std::result::Result::Ok(resolved)
                } else {
                    ::std::result::Result::Err(issues)
                }
            }
        }
    };
    let trait_methods = quote! {
        fn resolve_without_validation(self) -> #struct_name {
            self.resolve_internal(false).expect("validation disabled")
        }

        fn resolve(self) -> ::std::result::Result<#struct_name, ::std::vec::Vec<::caesura_options::OptionIssue>> {
            self.resolve_internal(true)
        }
    };
    ResolveImpl {
        inherent,
        trait_methods,
    }
}

/// Generate the `resolve_file_secrets` method for fields marked `#[options(file)]`.
///
/// - Returns nothing if no field is marked `#[options(file)]`
fn generate_resolve_file_secrets_method(fields: &[ParsedField]) -> Option<TokenStream2> {
    let reads: Vec<TokenStream2> = fields
        .iter()
        .filter_map(|f| {
            let file_ident = f.get_file_ident()?;
            let ident = &f.ident;
            let name = ident.to_string();
            Some(quote! {
                ::caesura_options::resolve_file_secret(#name, &mut self.#ident, &mut self.#file_ident)
            })
        })
        .collect();
    if reads.is_empty() {
        return None;
    }
    Some(quote! {
        /// Replace each `<field>_file` path with the contents of its file, stored in `<field>`.
        ///
        /// - Returns an issue for each file that conflicts, is missing, or can't be read
        pub fn resolve_file_secrets(&mut self) -> ::std::vec::Vec<::caesura_options::OptionIssue> {
            [#(#reads),*]
                .into_iter()
                .filter_map(::std::result::Result::err)
                .collect()
        }
    })
}

/// Generate a let binding for a field, applying `default_fn` if present.
fn generate_field_binding(f: &ParsedField) -> TokenStream2 {
    let ident = &f.ident;
    let mut expr = quote! { self.#ident };
    if let Some(default_fn) = &f.default_fn {
        expr = quote! { #expr.or_else(|| #default_fn(&defaults)) };
    }
    quote! { let #ident = #expr; }
}

/// Generate checks for required fields via [`OptionsValidator::check_set`].
fn generate_required_checks(fields: &[ParsedField]) -> TokenStream2 {
    let checks = fields.iter().filter(|f| f.is_required).map(|f| {
        let ident = &f.ident;
        let name = ident.to_string();
        let check = if let Some(file_ident) = f.get_file_ident() {
            quote! {
                validator.check_set_or_file(#name, &#ident, self.#file_ident.as_deref());
            }
        } else {
            quote! {
                validator.check_set(#name, &#ident);
            }
        };
        quote! {
            if validate {
                #check
            }
        }
    });
    quote! { #(#checks)* }
}

/// Generate a field initializer for struct construction.
fn generate_field_init(f: &ParsedField) -> TokenStream2 {
    let ident = &f.ident;
    if let Some(default_value) = &f.default_value {
        if f.is_option {
            quote! { #ident: #ident.or_else(|| #default_value) }
        } else {
            quote! { #ident: #ident.unwrap_or_else(|| #default_value) }
        }
    } else if f.is_option {
        quote! { #ident }
    } else {
        quote! { #ident: #ident.unwrap_or_default() }
    }
}

/// Generate the `Default` impl for the resolved struct.
pub fn generate_default_impl(struct_name: &Ident, fields: &[ParsedField]) -> TokenStream2 {
    let field_defaults = fields.iter().map(generate_field_default);
    quote! {
        impl ::std::default::Default for #struct_name {
            fn default() -> Self {
                Self {
                    #(#field_defaults),*
                }
            }
        }
    }
}

/// Generate a field initializer for the Default impl.
fn generate_field_default(f: &ParsedField) -> TokenStream2 {
    let ident = &f.ident;
    if f.is_option {
        quote! { #ident: ::std::option::Option::None }
    } else if let Some(default) = &f.default_value {
        quote! { #ident: #default }
    } else {
        quote! { #ident: ::std::default::Default::default() }
    }
}
