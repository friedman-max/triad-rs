#![doc = include_str!("../README.md")]
//!
//! Derive macros for triad-rs. Use them through `triad-rs-core` (`triad_core::prelude::*`).
//!
//! * `#[derive(DomainError)]`: stable error codes, HTTP statuses and hints in one place.
//! * `#[derive(Variants)]`: serde wire names of command and event variants as constants.
//!
//! Both read `#[serde(rename = "..")]` and `#[serde(rename_all = "..")]`, so the generated
//! names are the names on the wire. Generated code refers to `::triad_core`; when the crate is
//! a dependency under another name, say so with `#[triad(crate = "my_name")]` on the enum.

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as Tokens};
use quote::quote;
use syn::spanned::Spanned;
use syn::{
    Attribute, Data, DeriveInput, Expr, ExprLit, Ident, Lit, LitStr, Meta, parse_macro_input,
};

/// Implements `DomainError` and `ErrorCodes` for an error enum.
///
/// Every variant needs `#[triad(code = "aggregate.reason")]`; `http = 409` and
/// `hint = "what to do next"` are optional. The derive also adds one associated constant per
/// code, named after the variant in `SCREAMING_SNAKE_CASE` (`AlreadyDone` → `ALREADY_DONE`),
/// for use in `CommandDecl::errors` and in scenarios.
///
/// ```ignore
/// #[derive(Debug, thiserror::Error, Serialize, JsonSchema, DomainError)]
/// enum TaskError {
///     #[error("task is already done")]
///     #[triad(code = "task.already_done", http = 409, hint = "Reopen it first.")]
///     AlreadyDone,
/// }
/// ```
#[proc_macro_derive(DomainError, attributes(triad))]
pub fn derive_domain_error(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_domain_error(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Implements `Variants` for a command or event enum and adds one constant per variant.
///
/// The constant holds the serde wire name (the variant name, or its `rename`) and is named in
/// `SCREAMING_SNAKE_CASE`: `TaskEvent::COMPLETED == "Completed"`. Use the constants in
/// `CommandDecl::new`, `emits` and `EventDecl::new`; a typo is then a compile error instead of
/// a gate failure. `Variants::doc` returns each variant's first doc paragraph, which
/// `Declaration::events_of` and `Declaration::command_docs_of` use.
#[proc_macro_derive(Variants, attributes(triad))]
pub fn derive_variants(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_variants(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

struct VariantInfo {
    ident: Ident,
    wire: String,
    doc: String,
    attrs: Vec<Attribute>,
}

fn variants(input: &DeriveInput) -> syn::Result<Vec<VariantInfo>> {
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "triad derives work on enums (commands, events and errors are enums)",
        ));
    };
    let rename_all = serde_string(&input.attrs, "rename_all")?;
    data.variants
        .iter()
        .map(|variant| {
            let wire = match serde_string(&variant.attrs, "rename")? {
                Some(name) => name,
                None => match &rename_all {
                    Some(rule) => {
                        apply_rename_all(rule, &variant.ident.to_string()).ok_or_else(|| {
                            syn::Error::new(
                                input.span(),
                                format!("unsupported serde rename_all rule `{rule}`"),
                            )
                        })?
                    }
                    None => variant.ident.to_string(),
                },
            };
            Ok(VariantInfo {
                ident: variant.ident.clone(),
                wire,
                doc: doc_of(&variant.attrs),
                attrs: variant.attrs.clone(),
            })
        })
        .collect()
}

fn crate_path(attrs: &[Attribute]) -> syn::Result<Tokens> {
    for attr in attrs.iter().filter(|a| a.path().is_ident("triad")) {
        let mut found = None;
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("crate") {
                let value: LitStr = meta.value()?.parse()?;
                found = Some(value.parse::<syn::Path>()?);
                Ok(())
            } else {
                Err(meta.error("expected `crate = \"...\"` on the enum"))
            }
        })?;
        if let Some(path) = found {
            return Ok(quote!(::#path));
        }
    }
    Ok(quote!(::triad_core))
}

fn expand_domain_error(input: &DeriveInput) -> syn::Result<Tokens> {
    let krate = crate_path(&input.attrs)?;
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let mut arms = Vec::new();
    let mut decls = Vec::new();
    let mut consts = Vec::new();
    let mut codes = Vec::new();
    for variant in variants(input)? {
        let spec = error_spec(&variant)?;
        let ident = &variant.ident;
        let code = &spec.code;
        arms.push(quote!(Self::#ident { .. } => #code));
        codes.push(code.clone());
        let mut decl = quote!(#krate::ErrorDecl::new(#code));
        if let Some(status) = spec.http {
            decl = quote!(#decl.http(#status));
        }
        if let Some(hint) = &spec.hint {
            decl = quote!(#decl.hint(#hint));
        }
        decls.push(decl);
        let const_name = Ident::new(&screaming_snake(&ident.to_string()), ident.span());
        let doc = format!("The error code of [`{name}::{ident}`]: `{}`.", code.value());
        consts.push(quote!(#[doc = #doc] pub const #const_name: &'static str = #code;));
    }
    Ok(quote! {
        impl #impl_generics #krate::DomainError for #name #ty_generics #where_clause {
            fn code(&self) -> &'static str {
                match self { #(#arms,)* }
            }
        }
        impl #impl_generics #krate::ErrorCodes for #name #ty_generics #where_clause {
            const CODES: &'static [&'static str] = &[#(#codes),*];
            fn error_decls() -> ::std::vec::Vec<#krate::ErrorDecl> {
                ::std::vec![#(#decls),*]
            }
        }
        #[allow(missing_docs)]
        impl #impl_generics #name #ty_generics #where_clause {
            #(#consts)*
        }
    })
}

struct ErrorSpec {
    code: LitStr,
    http: Option<u16>,
    hint: Option<LitStr>,
}

fn error_spec(variant: &VariantInfo) -> syn::Result<ErrorSpec> {
    let mut code = None;
    let mut http = None;
    let mut hint = None;
    for attr in variant.attrs.iter().filter(|a| a.path().is_ident("triad")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("code") {
                let value: LitStr = meta.value()?.parse()?;
                if !valid_code(&value.value()) {
                    return Err(syn::Error::new(
                        value.span(),
                        "error codes look like `aggregate.reason`: lowercase, digits and `_`, one dot",
                    ));
                }
                code = Some(value);
            } else if meta.path.is_ident("http") {
                let value: syn::LitInt = meta.value()?.parse()?;
                let status: u16 = value.base10_parse()?;
                if !(100..=599).contains(&status) {
                    return Err(syn::Error::new(value.span(), "HTTP status must be 100..=599"));
                }
                http = Some(status);
            } else if meta.path.is_ident("hint") {
                hint = Some(meta.value()?.parse()?);
            } else {
                return Err(meta.error("expected `code`, `http` or `hint`"));
            }
            Ok(())
        })?;
    }
    let code = code.ok_or_else(|| {
        syn::Error::new(
            variant.ident.span(),
            format!(
                "`{}` needs #[triad(code = \"aggregate.reason\")]",
                variant.ident
            ),
        )
    })?;
    Ok(ErrorSpec { code, http, hint })
}

fn expand_variants(input: &DeriveInput) -> syn::Result<Tokens> {
    let krate = crate_path(&input.attrs)?;
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let infos = variants(input)?;
    let mut arms = Vec::new();
    let mut names = Vec::new();
    let mut doc_arms = Vec::new();
    let mut consts = Vec::new();
    for info in &infos {
        let ident = &info.ident;
        let wire = LitStr::new(&info.wire, Span::call_site());
        let doc = LitStr::new(&info.doc, Span::call_site());
        arms.push(quote!(Self::#ident { .. } => #wire));
        doc_arms.push(quote!(#wire => #doc));
        names.push(wire.clone());
        let const_name = Ident::new(&screaming_snake(&ident.to_string()), ident.span());
        let const_doc = format!("Wire name of [`{name}::{ident}`]: `{}`.", info.wire);
        consts.push(quote!(#[doc = #const_doc] pub const #const_name: &'static str = #wire;));
    }
    Ok(quote! {
        impl #impl_generics #krate::Variants for #name #ty_generics #where_clause {
            const NAMES: &'static [&'static str] = &[#(#names),*];
            fn variant(&self) -> &'static str {
                match self { #(#arms,)* }
            }
            fn doc(name: &str) -> &'static str {
                match name { #(#doc_arms,)* _ => "" }
            }
        }
        #[allow(missing_docs)]
        impl #impl_generics #name #ty_generics #where_clause {
            #(#consts)*
        }
    })
}

/// The value of `#[serde(key = "...")]`, if present.
fn serde_string(attrs: &[Attribute], key: &str) -> syn::Result<Option<String>> {
    let mut found = None;
    for attr in attrs.iter().filter(|a| a.path().is_ident("serde")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident(key) {
                if let Ok(value) = meta.value() {
                    let lit: LitStr = value.parse()?;
                    found = Some(lit.value());
                }
            } else if meta.input.peek(syn::Token![=]) {
                // Skip `other = "..."` without failing on attributes we do not read.
                let _: Expr = meta.value()?.parse()?;
            } else if meta.input.peek(syn::token::Paren) {
                let _content;
                syn::parenthesized!(_content in meta.input);
                let _rest: Tokens = _content.parse()?;
            }
            Ok(())
        })?;
    }
    Ok(found)
}

/// The doc comment of an item, as one line (paragraphs after the first are dropped).
fn doc_of(attrs: &[Attribute]) -> String {
    let mut lines = Vec::new();
    for attr in attrs {
        if let Meta::NameValue(nv) = &attr.meta {
            if nv.path.is_ident("doc") {
                if let Expr::Lit(ExprLit {
                    lit: Lit::Str(text),
                    ..
                }) = &nv.value
                {
                    lines.push(text.value().trim().to_owned());
                }
            }
        }
    }
    let first_paragraph: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .take_while(|line| !line.is_empty())
        .collect();
    first_paragraph.join(" ")
}

fn valid_code(code: &str) -> bool {
    let Some((left, right)) = code.split_once('.') else {
        return false;
    };
    let part = |s: &str| {
        s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    part(left) && part(right)
}

fn words(pascal: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for c in pascal.chars() {
        if c.is_uppercase() || words.is_empty() {
            words.push(String::new());
        }
        if let Some(last) = words.last_mut() {
            last.extend(c.to_lowercase());
        }
    }
    words
}

fn screaming_snake(pascal: &str) -> String {
    words(pascal).join("_").to_uppercase()
}

fn apply_rename_all(rule: &str, variant: &str) -> Option<String> {
    let words = words(variant);
    let capitalize = |w: &String| {
        let mut chars = w.chars();
        chars
            .next()
            .map(|c| c.to_uppercase().chain(chars).collect::<String>())
            .unwrap_or_default()
    };
    Some(match rule {
        "lowercase" => variant.to_lowercase(),
        "UPPERCASE" => variant.to_uppercase(),
        "PascalCase" => variant.to_owned(),
        "camelCase" => {
            let mut out = words.first().cloned().unwrap_or_default();
            out.extend(words.iter().skip(1).map(capitalize));
            out
        }
        "snake_case" => words.join("_"),
        "SCREAMING_SNAKE_CASE" => words.join("_").to_uppercase(),
        "kebab-case" => words.join("-"),
        "SCREAMING-KEBAB-CASE" => words.join("-").to_uppercase(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{apply_rename_all, screaming_snake, valid_code};

    #[test]
    fn names() {
        assert_eq!(screaming_snake("AlreadyDone"), "ALREADY_DONE");
        assert_eq!(screaming_snake("Open"), "OPEN");
        assert_eq!(
            apply_rename_all("snake_case", "TrialStarted").unwrap(),
            "trial_started"
        );
        assert_eq!(
            apply_rename_all("camelCase", "TrialStarted").unwrap(),
            "trialStarted"
        );
        assert_eq!(apply_rename_all("kebab-case", "A").unwrap(), "a");
        assert!(apply_rename_all("Title Case", "A").is_none());
    }

    #[test]
    fn codes() {
        assert!(valid_code("task.not_done"));
        assert!(valid_code("a1.b_2"));
        assert!(!valid_code("Task.not_done"));
        assert!(!valid_code("task"));
        assert!(!valid_code("task.not.done"));
    }
}
