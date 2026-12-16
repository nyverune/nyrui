//! Implementation of the `#[action]` attribute macro and `#[derive(Validate)]` macro
//! (**RFC-0002 §4.4 & §4.5**).

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use std::collections::BTreeSet;
use syn::{
    Attribute, DeriveInput, Expr, ExprLit, FnArg, GenericArgument, Ident, ItemFn, Lit, LitStr,
    Meta, Pat, PatIdent, Path, PathArguments, Result, ReturnType, Token, Type, bracketed,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    spanned::Spanned,
};

// -----------------------------------------------------------------------------
// #[derive(Validate)]
// -----------------------------------------------------------------------------

pub fn expand_derive_validate(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let core = crate::crate_path::nyrui_core();

    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics #core::action::Validate for #ident #ty_generics #where_clause {
            #[inline]
            fn validate(
                &self,
            ) -> ::core::result::Result<(), #core::action::ValidationErrors> {
                ::core::result::Result::Ok(())
            }
        }
    })
}

// -----------------------------------------------------------------------------
// #[action(...)] argument parsing
// -----------------------------------------------------------------------------

struct CliSpec {
    segments: Vec<String>,
}

struct AliasesSpec {
    key_span: Span,
    values: Vec<(String, Span)>,
}

struct ActionArgs {
    id: LitStr,
    cli: Option<CliSpec>,
    aliases: Option<AliasesSpec>,
    about: Option<LitStr>,
    validate: Option<Path>,
}

impl Parse for ActionArgs {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut id: Option<LitStr> = None;
        let mut cli: Option<CliSpec> = None;
        let mut aliases: Option<AliasesSpec> = None;
        let mut about: Option<(LitStr, Span)> = None;
        let mut validate: Option<Path> = None;

        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let _eq: Token![=] = input.parse()?;

            match key.to_string().as_str() {
                "id" => {
                    if id.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "duplicate `id` argument in `#[action(...)]`",
                        ));
                    }
                    let lit: LitStr = input.parse()?;
                    let value = lit.value();
                    if value.trim().is_empty() {
                        return Err(syn::Error::new_spanned(
                            lit,
                            "`id` in `#[action(...)]` must not be empty",
                        ));
                    }
                    id = Some(lit);
                }
                "cli" => {
                    if cli.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "duplicate `cli` argument in `#[action(...)]`",
                        ));
                    }
                    cli = Some(parse_cli_spec(input)?);
                }
                "aliases" => {
                    if aliases.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "duplicate `aliases` argument in `#[action(...)]`",
                        ));
                    }
                    let values = parse_string_array(input, "aliases")?;
                    aliases = Some(AliasesSpec {
                        key_span: key.span(),
                        values,
                    });
                }
                "about" => {
                    if about.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "duplicate `about` argument in `#[action(...)]`",
                        ));
                    }
                    let lit: LitStr = input.parse()?;
                    about = Some((lit, key.span()));
                }
                "validate" => {
                    if validate.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "duplicate `validate` argument in `#[action(...)]`",
                        ));
                    }
                    let path: Path = input.parse()?;
                    validate = Some(path);
                }
                other => {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!(
                            "unknown `#[action]` argument `{other}`; expected one of `id`, `cli`, `aliases`, `about`, `validate`"
                        ),
                    ));
                }
            }

            if !input.is_empty() {
                let _comma: Token![,] = input.parse()?;
            }
        }

        let Some(id) = id else {
            return Err(syn::Error::new(
                Span::call_site(),
                "missing required `id = \"...\"` argument in `#[action(...)]`",
            ));
        };

        if let Some(ref alias_spec) = aliases {
            let Some(ref cli_spec) = cli else {
                return Err(syn::Error::new(
                    alias_spec.key_span,
                    "`aliases` requires `cli = \"...\"` to be specified on `#[action]`",
                ));
            };

            let canonical_leaf = cli_spec
                .segments
                .last()
                .map(String::as_str)
                .unwrap_or_default();
            let mut seen = BTreeSet::new();
            for (alias, span) in &alias_spec.values {
                if alias.is_empty() || alias.chars().any(char::is_whitespace) {
                    return Err(syn::Error::new(
                        *span,
                        format!(
                            "invalid CLI alias `{alias}`: must be non-empty without whitespace"
                        ),
                    ));
                }
                if alias == canonical_leaf {
                    return Err(syn::Error::new(
                        *span,
                        format!(
                            "CLI alias `{alias}` duplicates the canonical command name `{canonical_leaf}`"
                        ),
                    ));
                }
                if !seen.insert(alias.as_str()) {
                    return Err(syn::Error::new(
                        *span,
                        format!("duplicate CLI alias `{alias}` in `#[action(...)]`"),
                    ));
                }
            }
        }

        if let Some((_, about_span)) = &about
            && cli.is_none()
        {
            return Err(syn::Error::new(
                *about_span,
                "`about` requires `cli = \"...\"` to be specified on `#[action]`",
            ));
        }

        Ok(Self {
            id,
            cli,
            aliases,
            about: about.map(|(lit, _)| lit),
            validate,
        })
    }
}

fn parse_cli_spec(input: ParseStream<'_>) -> Result<CliSpec> {
    if input.peek(syn::token::Bracket) {
        let items = parse_string_array(input, "cli")?;
        if items.is_empty() {
            return Err(syn::Error::new(
                input.span(),
                "`cli` command path in `#[action(...)]` must contain at least one segment",
            ));
        }
        let mut segments = Vec::with_capacity(items.len());
        for (segment, span) in items {
            if segment.is_empty() || segment.chars().any(char::is_whitespace) {
                return Err(syn::Error::new(
                    span,
                    format!(
                        "invalid CLI command path segment `{segment}`: must be non-empty without whitespace"
                    ),
                ));
            }
            segments.push(segment);
        }
        Ok(CliSpec { segments })
    } else if input.peek(LitStr) {
        let lit: LitStr = input.parse()?;
        let segments: Vec<String> = lit.value().split_whitespace().map(str::to_owned).collect();
        if segments.is_empty() {
            return Err(syn::Error::new_spanned(
                lit,
                "`cli` command path in `#[action(...)]` must not be empty",
            ));
        }
        Ok(CliSpec { segments })
    } else {
        Err(input.error(
            "`cli` in `#[action(...)]` must be a string literal (e.g. `cli = \"list\"` or `cli = \"identity create\"`) or string array",
        ))
    }
}

fn parse_string_array(input: ParseStream<'_>, field_name: &str) -> Result<Vec<(String, Span)>> {
    if !input.peek(syn::token::Bracket) {
        return Err(input.error(format!(
            "`{field_name}` in `#[action(...)]` must be an array of string literals (e.g. `{field_name} = [\"ls\"]`)"
        )));
    }
    let content;
    bracketed!(content in input);
    let items: Punctuated<LitStr, Token![,]> =
        content.parse_terminated(<LitStr as Parse>::parse, Token![,])?;
    Ok(items
        .into_iter()
        .map(|lit| (lit.value(), lit.span()))
        .collect())
}

// -----------------------------------------------------------------------------
// Function parameter & doc-comment handling
// -----------------------------------------------------------------------------

enum ParamSlot {
    Ctx {
        pat: Pat,
        ty: Type,
    },
    Input {
        ident: Ident,
        mutability: Option<syn::token::Mut>,
        ty: Type,
        field_attrs: Vec<Attribute>,
        fn_param_attrs: Vec<Attribute>,
    },
}

struct ExtractedDocs {
    short: String,
    long: Option<String>,
    full: String,
}

// -----------------------------------------------------------------------------
// Main #[action] expansion
// -----------------------------------------------------------------------------

pub fn expand_action(attr_args: TokenStream, item: ItemFn) -> Result<TokenStream> {
    let args: ActionArgs = syn::parse2(attr_args)?;
    let sig = &item.sig;

    if sig.asyncness.is_none() {
        return Err(syn::Error::new(
            sig.fn_token.span(),
            "`#[action]` functions must be `async`",
        ));
    }
    if let Some(unsafety) = sig.unsafety {
        return Err(syn::Error::new(
            unsafety.span(),
            "`#[action]` functions cannot be `unsafe`",
        ));
    }
    if let Some(constness) = sig.constness {
        return Err(syn::Error::new(
            constness.span(),
            "`#[action]` functions cannot be `const`",
        ));
    }
    if let Some(abi) = &sig.abi {
        return Err(syn::Error::new_spanned(
            abi,
            "`#[action]` functions cannot specify an `extern` ABI",
        ));
    }
    if let Some(variadic) = &sig.variadic {
        return Err(syn::Error::new_spanned(
            variadic,
            "`#[action]` functions cannot be variadic",
        ));
    }
    if !sig.generics.params.is_empty() || sig.generics.where_clause.is_some() {
        return Err(syn::Error::new_spanned(
            &sig.generics,
            "`#[action]` functions cannot declare generic parameters",
        ));
    }

    let (ret_ty, output_ty) = extract_result_output(&sig.output, sig)?;

    let action_name_str = to_pascal_case(&sig.ident.to_string()).ok_or_else(|| {
        syn::Error::new_spanned(
            &sig.ident,
            "`#[action]` function name must contain at least one alphanumeric character",
        )
    })?;
    let action_ident = Ident::new(&action_name_str, sig.ident.span());
    let input_ident = format_ident!("{}Input", action_ident, span = sig.ident.span());

    let is_cli = args.cli.is_some();

    // Parse parameters into `&AppContext` (optional, at most one) and input fields.
    let mut params: Vec<ParamSlot> = Vec::new();
    let mut has_ctx = false;

    for fn_arg in &sig.inputs {
        match fn_arg {
            FnArg::Receiver(receiver) => {
                return Err(syn::Error::new_spanned(
                    receiver,
                    "`#[action]` functions cannot take a `self` receiver",
                ));
            }
            FnArg::Typed(pat_type) => {
                match classify_app_context_ref(&pat_type.ty) {
                    AppContextKind::SharedRef => {
                        if has_ctx {
                            return Err(syn::Error::new_spanned(
                                pat_type,
                                "`#[action]` functions can accept at most one `&AppContext` parameter",
                            ));
                        }
                        if let Some(bad_attr) = pat_type
                            .attrs
                            .iter()
                            .find(|a| a.path().is_ident("arg") || a.path().is_ident("command"))
                        {
                            return Err(syn::Error::new_spanned(
                                bad_attr,
                                "`#[arg(...)]` / `#[command(...)]` cannot be applied to an `&AppContext` parameter",
                            ));
                        }
                        has_ctx = true;
                        params.push(ParamSlot::Ctx {
                            pat: (*pat_type.pat).clone(),
                            ty: (*pat_type.ty).clone(),
                        });
                        continue;
                    }
                    AppContextKind::MutRef => {
                        return Err(syn::Error::new_spanned(
                            &pat_type.ty,
                            "`AppContext` parameter must be an immutable reference (`&AppContext`)",
                        ));
                    }
                    AppContextKind::Other => {}
                }

                let Pat::Ident(PatIdent {
                    by_ref,
                    mutability,
                    ident,
                    subpat,
                    ..
                }) = pat_type.pat.as_ref()
                else {
                    return Err(syn::Error::new_spanned(
                        &pat_type.pat,
                        "`#[action]` input parameters must be simple identifiers (e.g. `provider: Option<String>`)",
                    ));
                };

                if by_ref.is_some() || subpat.is_some() {
                    return Err(syn::Error::new_spanned(
                        &pat_type.pat,
                        "`#[action]` input parameters cannot use `ref` or `@` subpatterns",
                    ));
                }

                if !is_cli
                    && let Some(clap_attr) = pat_type
                        .attrs
                        .iter()
                        .find(|a| a.path().is_ident("arg") || a.path().is_ident("command"))
                {
                    return Err(syn::Error::new_spanned(
                        clap_attr,
                        "`#[arg(...)]` / `#[command(...)]` requires `cli = \"...\"` on `#[action]`",
                    ));
                }

                let field_attrs = pat_type.attrs.clone();
                let fn_param_attrs = pat_type
                    .attrs
                    .iter()
                    .filter(|a| {
                        a.path().is_ident("allow")
                            || a.path().is_ident("expect")
                            || a.path().is_ident("cfg")
                    })
                    .cloned()
                    .collect();

                params.push(ParamSlot::Input {
                    ident: ident.clone(),
                    mutability: *mutability,
                    ty: (*pat_type.ty).clone(),
                    field_attrs,
                    fn_param_attrs,
                });
            }
        }
    }

    // Partition attributes on the annotated function.
    let mut doc_attrs: Vec<&Attribute> = Vec::new();
    let mut cfg_attrs: Vec<&Attribute> = Vec::new();
    let mut lint_attrs: Vec<&Attribute> = Vec::new();
    let mut other_attrs: Vec<&Attribute> = Vec::new();

    for attr in &item.attrs {
        if attr.path().is_ident("doc") {
            doc_attrs.push(attr);
        } else if attr.path().is_ident("cfg") {
            cfg_attrs.push(attr);
        } else if attr.path().is_ident("allow")
            || attr.path().is_ident("expect")
            || attr.path().is_ident("warn")
            || attr.path().is_ident("deny")
        {
            lint_attrs.push(attr);
        } else {
            other_attrs.push(attr);
        }
    }

    let extracted_docs = extract_doc_comments(&doc_attrs);
    let cli_about = args
        .about
        .as_ref()
        .map(LitStr::value)
        .unwrap_or_else(|| extracted_docs.short.clone());
    let clap_long_about: Option<String> = if args.about.is_some() {
        if !extracted_docs.full.is_empty() && extracted_docs.full != cli_about {
            Some(extracted_docs.full.clone())
        } else {
            None
        }
    } else {
        extracted_docs.long.clone()
    };

    let vis = &item.vis;
    let input_fields: Vec<(&Ident, &Type, &[Attribute])> = params
        .iter()
        .filter_map(|slot| match slot {
            ParamSlot::Input {
                ident,
                ty,
                field_attrs,
                ..
            } => Some((ident, ty, field_attrs.as_slice())),
            ParamSlot::Ctx { .. } => None,
        })
        .collect();

    let input_doc = format!("Input parameters for [`{action_ident}`].");

    let clap_command_attr = if is_cli {
        let about_tok = if cli_about.is_empty() {
            quote!(None)
        } else {
            quote!(#cli_about)
        };
        let long_about_tok = match &clap_long_about {
            Some(long) => quote!(#long),
            None => quote!(None),
        };
        quote!(#[command(about = #about_tok, long_about = #long_about_tok)])
    } else {
        quote!()
    };

    let core = crate::crate_path::nyrui_core();
    let cli_crate = crate::crate_path::nyrui_cli();
    let clap_crate = crate::crate_path::clap();

    let input_struct_def = if input_fields.is_empty() {
        let clap_derive = if is_cli {
            quote!(, #clap_crate::Args)
        } else {
            quote!()
        };
        quote! {
            #(#cfg_attrs)*
            #(#lint_attrs)*
            #[doc = #input_doc]
            #[derive(
                ::core::marker::Copy,
                ::core::clone::Clone,
                ::core::fmt::Debug,
                ::core::default::Default,
                ::core::cmp::Eq,
                ::core::cmp::PartialEq
                #clap_derive
            )]
            #clap_command_attr
            #vis struct #input_ident;
        }
    } else {
        let clap_derive = if is_cli {
            quote!(, #clap_crate::Args)
        } else {
            quote!()
        };
        let field_defs = input_fields.iter().map(|(ident, ty, attrs)| {
            quote! {
                #(#attrs)*
                pub #ident: #ty
            }
        });
        quote! {
            #(#cfg_attrs)*
            #(#lint_attrs)*
            #[doc = #input_doc]
            #[derive(
                ::core::clone::Clone,
                ::core::fmt::Debug,
                ::core::cmp::PartialEq
                #clap_derive
            )]
            #clap_command_attr
            #vis struct #input_ident {
                #(#field_defs,)*
            }
        }
    };

    let validate_body = match &args.validate {
        Some(validator_path) => quote!(#validator_path(self)),
        None => quote!(::core::result::Result::Ok(())),
    };

    let validate_impl = quote! {
        #(#cfg_attrs)*
        #[automatically_derived]
        impl #core::action::Validate for #input_ident {
            #[inline]
            fn validate(
                &self,
            ) -> ::core::result::Result<(), #core::action::ValidationErrors> {
                #validate_body
            }
        }
    };

    // Build inner async helper function and invocation arguments preserving declared parameter order.
    let mut helper_params = Vec::with_capacity(params.len());
    let mut call_args = Vec::with_capacity(params.len());
    let mut destructure_idents = Vec::new();

    for slot in &params {
        match slot {
            ParamSlot::Ctx { pat, ty } => {
                helper_params.push(quote!(#pat: #ty));
                call_args.push(quote!(__nyrui_action_ctx));
            }
            ParamSlot::Input {
                ident,
                mutability,
                ty,
                fn_param_attrs,
                ..
            } => {
                helper_params.push(quote!(#(#fn_param_attrs)* #mutability #ident: #ty));
                call_args.push(quote!(#ident));
                destructure_idents.push(ident);
            }
        }
    }

    let ignore_ctx = if has_ctx {
        quote!()
    } else {
        quote!(let _ = __nyrui_action_ctx;)
    };

    let unpack_input = if destructure_idents.is_empty() {
        quote!(let _ = __nyrui_action_input;)
    } else {
        quote!(let #input_ident { #(#destructure_idents,)* } = __nyrui_action_input;)
    };

    let id_lit = &args.id;
    let body = &item.block;

    let action_impl = quote! {
        #(#cfg_attrs)*
        #[automatically_derived]
        impl #core::action::Action for #action_ident {
            const ID: &'static str = #id_lit;
            type Input = #input_ident;
            type Output = #output_ty;

            fn execute<'a>(
                __nyrui_action_ctx: &'a #core::action::AppContext,
                __nyrui_action_input: Self::Input,
            ) -> #core::action::BoxFuture<
                'a,
                ::core::result::Result<Self::Output, #core::action::AppError>,
            > {
                #(#lint_attrs)*
                #[allow(clippy::too_many_arguments)]
                async fn __nyrui_execute_impl(#(#helper_params,)*) -> #ret_ty #body

                ::std::boxed::Box::pin(async move {
                    #ignore_ctx
                    #unpack_input
                    __nyrui_execute_impl(#(#call_args,)*).await
                })
            }
        }
    };

    let cli_action_impl = if let Some(cli_spec) = &args.cli {
        let segments = &cli_spec.segments;
        let aliases: Vec<&str> = args
            .aliases
            .as_ref()
            .map(|spec| spec.values.iter().map(|(s, _)| s.as_str()).collect())
            .unwrap_or_default();
        quote! {
            #(#cfg_attrs)*
            #[automatically_derived]
            impl #cli_crate::CliAction for #action_ident {
                const COMMAND_PATH: &'static [&'static str] = &[#(#segments),*];
                const ABOUT: &'static str = #cli_about;
                const ALIASES: &'static [&'static str] = &[#(#aliases),*];
            }
        }
    } else {
        quote!()
    };

    let expanded = quote! {
        #(#cfg_attrs)*
        #(#doc_attrs)*
        #(#lint_attrs)*
        #(#other_attrs)*
        #[derive(
            ::core::marker::Copy,
            ::core::clone::Clone,
            ::core::fmt::Debug,
            ::core::default::Default,
            ::core::cmp::Eq,
            ::core::cmp::PartialEq,
        )]
        #vis struct #action_ident;

        #input_struct_def

        #validate_impl

        #action_impl

        #cli_action_impl
    };

    Ok(expanded)
}

// -----------------------------------------------------------------------------
// Helper functions
// -----------------------------------------------------------------------------

enum AppContextKind {
    SharedRef,
    MutRef,
    Other,
}

fn classify_app_context_ref(ty: &Type) -> AppContextKind {
    let Type::Reference(type_ref) = ty else {
        return AppContextKind::Other;
    };
    let elem = match type_ref.elem.as_ref() {
        Type::Group(group) => group.elem.as_ref(),
        other => other,
    };
    let Type::Path(type_path) = elem else {
        return AppContextKind::Other;
    };
    let is_app_ctx = type_path.qself.is_none()
        && type_path
            .path
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "AppContext");
    if !is_app_ctx {
        return AppContextKind::Other;
    }
    if type_ref.mutability.is_some() {
        AppContextKind::MutRef
    } else {
        AppContextKind::SharedRef
    }
}

fn extract_result_output(output: &ReturnType, sig: &syn::Signature) -> Result<(Type, Type)> {
    let ret_ty = match output {
        ReturnType::Default => {
            return Err(syn::Error::new_spanned(
                sig,
                "`#[action]` functions must specify a return type `-> Result<Output, AppError>`",
            ));
        }
        ReturnType::Type(_, ty) => ty.as_ref().clone(),
    };

    let unwrapped = match &ret_ty {
        Type::Group(group) => group.elem.as_ref(),
        other => other,
    };

    if let Type::Path(type_path) = unwrapped
        && type_path.qself.is_none()
        && let Some(last_seg) = type_path.path.segments.last()
        && let PathArguments::AngleBracketed(angle_args) = &last_seg.arguments
    {
        let seg_name = last_seg.ident.to_string();
        let type_args: Vec<&Type> = angle_args
            .args
            .iter()
            .filter_map(|arg| match arg {
                GenericArgument::Type(t) => Some(t),
                _ => None,
            })
            .collect();

        let valid_result = (seg_name == "Result" && (type_args.len() == 1 || type_args.len() == 2))
            || (seg_name.ends_with("Result") && type_args.len() == 1);

        if valid_result && let Some(&ok_ty) = type_args.first() {
            return Ok((ret_ty.clone(), ok_ty.clone()));
        }
    }

    Err(syn::Error::new_spanned(
        &ret_ty,
        "`#[action]` functions must return `Result<Output, AppError>`",
    ))
}

fn to_pascal_case(ident: &str) -> Option<String> {
    let raw = ident.strip_prefix("r#").unwrap_or(ident);
    let mut out = String::with_capacity(raw.len());
    for part in raw.split('_') {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            for upper in first.to_uppercase() {
                out.push(upper);
            }
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn extract_doc_comments(doc_attrs: &[&Attribute]) -> ExtractedDocs {
    let mut raw_lines: Vec<String> = Vec::new();
    for attr in doc_attrs {
        if let Meta::NameValue(nv) = &attr.meta
            && let Expr::Lit(ExprLit {
                lit: Lit::Str(lit_str),
                ..
            }) = &nv.value
        {
            for line in lit_str.value().split('\n') {
                raw_lines.push(line.trim_end().to_owned());
            }
        }
    }

    // Compute minimum leading indentation across non-empty lines.
    let min_indent = raw_lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);

    let normalized: Vec<String> = raw_lines
        .into_iter()
        .map(|line| {
            if line.trim().is_empty() {
                String::new()
            } else if line.len() >= min_indent {
                line[min_indent..].to_owned()
            } else {
                line.trim_start().to_owned()
            }
        })
        .collect();

    // Trim leading and trailing blank lines.
    let first_non_empty = normalized.iter().position(|l| !l.is_empty());
    let last_non_empty = normalized.iter().rposition(|l| !l.is_empty());
    let (Some(start), Some(end)) = (first_non_empty, last_non_empty) else {
        return ExtractedDocs {
            short: String::new(),
            long: None,
            full: String::new(),
        };
    };

    let trimmed = &normalized[start..=end];

    // Group into paragraphs separated by one or more empty lines.
    let mut paragraphs: Vec<Vec<&str>> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in trimmed {
        if line.is_empty() {
            if !current.is_empty() {
                paragraphs.push(std::mem::take(&mut current));
            }
        } else {
            current.push(line.as_str());
        }
    }
    if !current.is_empty() {
        paragraphs.push(current);
    }

    let short = paragraphs
        .first()
        .map(|p| {
            p.iter()
                .map(|line| line.trim())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();

    let full = paragraphs
        .iter()
        .map(|p| p.join("\n"))
        .collect::<Vec<_>>()
        .join("\n\n");

    let long = if paragraphs.len() > 1 {
        Some(full.clone())
    } else {
        None
    };

    ExtractedDocs { short, long, full }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn pascal_case_conversions() {
        assert_eq!(
            to_pascal_case("list_identities").as_deref(),
            Some("ListIdentities")
        );
        assert_eq!(to_pascal_case("ping").as_deref(), Some("Ping"));
        assert_eq!(
            to_pascal_case("ListIdentities").as_deref(),
            Some("ListIdentities")
        );
        assert_eq!(to_pascal_case("sync_v2_now").as_deref(), Some("SyncV2Now"));
        assert_eq!(to_pascal_case("r#type").as_deref(), Some("Type"));
        assert_eq!(to_pascal_case("___"), None);
    }

    #[test]
    fn doc_comment_single_and_multi_paragraph_extraction() {
        let single_attrs: Vec<Attribute> =
            vec![parse_quote!(#[doc = " List registered SSH identities."])];
        let single_refs: Vec<&Attribute> = single_attrs.iter().collect();
        let single = extract_doc_comments(&single_refs);
        assert_eq!(single.short, "List registered SSH identities.");
        assert_eq!(single.long, None);
        assert_eq!(single.full, "List registered SSH identities.");

        let wrapped_attrs: Vec<Attribute> = vec![
            parse_quote!(#[doc = " List registered SSH identities"]),
            parse_quote!(#[doc = " filtered by provider."]),
        ];
        let wrapped_refs: Vec<&Attribute> = wrapped_attrs.iter().collect();
        let wrapped = extract_doc_comments(&wrapped_refs);
        assert_eq!(
            wrapped.short,
            "List registered SSH identities filtered by provider."
        );
        assert_eq!(wrapped.long, None);

        let multi_attrs: Vec<Attribute> = vec![
            parse_quote!(#[doc = " List registered SSH identities."]),
            parse_quote!(#[doc = ""]),
            parse_quote!(#[doc = " Supported filters:"]),
            parse_quote!(#[doc = " - github"]),
            parse_quote!(#[doc = " - gitlab"]),
        ];
        let multi_refs: Vec<&Attribute> = multi_attrs.iter().collect();
        let multi = extract_doc_comments(&multi_refs);
        assert_eq!(multi.short, "List registered SSH identities.");
        assert_eq!(
            multi.long.as_deref(),
            Some("List registered SSH identities.\n\nSupported filters:\n- github\n- gitlab")
        );
    }

    #[test]
    fn doc_comment_empty_and_doc_hidden_ignored() {
        let attrs: Vec<Attribute> = vec![parse_quote!(#[doc(hidden)])];
        let refs: Vec<&Attribute> = attrs.iter().collect();
        let docs = extract_doc_comments(&refs);
        assert_eq!(docs.short, "");
        assert_eq!(docs.long, None);
        assert_eq!(docs.full, "");
    }
}
