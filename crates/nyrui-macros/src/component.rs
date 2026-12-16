//! Implementation of the `#[component]` attribute macro for stateless functional components
//! (**RFC-0001 §6.1**).

use crate::props::expand_component_props;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Attribute, DeriveInput, FnArg, GenericParam, Ident, ItemFn, Pat, PatIdent, Result, ReturnType,
    Type, parse_quote, spanned::Spanned,
};

struct ComponentPropParam {
    ident: Ident,
    mutability: Option<syn::token::Mut>,
    ty: Type,
    attrs: Vec<Attribute>,
}

struct RenderCtxParam {
    pat: Pat,
}

pub fn expand_component(attr_args: TokenStream, item: ItemFn) -> Result<TokenStream> {
    if !attr_args.is_empty() {
        return Err(syn::Error::new_spanned(
            attr_args,
            "`#[component]` does not accept attribute arguments",
        ));
    }

    let sig = &item.sig;
    if let Some(asyncness) = sig.asyncness {
        return Err(syn::Error::new(
            asyncness.span(),
            "`#[component]` functions cannot be `async`",
        ));
    }
    if let Some(unsafety) = sig.unsafety {
        return Err(syn::Error::new(
            unsafety.span(),
            "`#[component]` functions cannot be `unsafe`",
        ));
    }
    if let Some(constness) = sig.constness {
        return Err(syn::Error::new(
            constness.span(),
            "`#[component]` functions cannot be `const`",
        ));
    }
    if let Some(abi) = &sig.abi {
        return Err(syn::Error::new_spanned(
            abi,
            "`#[component]` functions cannot specify an `extern` ABI",
        ));
    }
    if let Some(variadic) = &sig.variadic {
        return Err(syn::Error::new_spanned(
            variadic,
            "`#[component]` functions cannot be variadic",
        ));
    }

    let ret_ty = match &sig.output {
        ReturnType::Default => {
            return Err(syn::Error::new_spanned(
                sig,
                "`#[component]` functions must specify a return type (typically `-> UiNode`)",
            ));
        }
        ReturnType::Type(_, ty) => ty.as_ref().clone(),
    };

    let vis = &item.vis;
    let comp_ident = &sig.ident;
    let props_ident = format_ident!("{}Props", comp_ident);
    let builder_ident = format_ident!("{}Builder", props_ident);
    let generics = &sig.generics;
    let has_generics = !generics.params.is_empty();

    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

    // Separate user doc/cfg/allow attributes carried on the function onto the generated component.
    let comp_attrs: Vec<&Attribute> = item.attrs.iter().collect();

    // Parse function parameters into prop fields and an optional `&RenderContext<...>` param.
    let mut prop_params: Vec<ComponentPropParam> = Vec::new();
    let mut ctx_param: Option<RenderCtxParam> = None;

    for input in &sig.inputs {
        match input {
            FnArg::Receiver(receiver) => {
                return Err(syn::Error::new_spanned(
                    receiver,
                    "`#[component]` functions cannot take a `self` receiver",
                ));
            }
            FnArg::Typed(pat_type) => {
                if is_render_context_ref(&pat_type.ty) {
                    if ctx_param.is_some() {
                        return Err(syn::Error::new_spanned(
                            pat_type,
                            "`#[component]` functions can accept at most one `&RenderContext` parameter",
                        ));
                    }
                    if pat_type.attrs.iter().any(|a| a.path().is_ident("prop")) {
                        return Err(syn::Error::new_spanned(
                            pat_type,
                            "`#[prop(...)]` cannot be applied to a `RenderContext` parameter",
                        ));
                    }
                    ctx_param = Some(RenderCtxParam {
                        pat: (*pat_type.pat).clone(),
                    });
                    continue;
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
                        "`#[component]` prop parameters must be simple identifiers (e.g. `label: SharedStr`)",
                    ));
                };

                if by_ref.is_some() || subpat.is_some() {
                    return Err(syn::Error::new_spanned(
                        &pat_type.pat,
                        "`#[component]` prop parameters cannot use `ref` or `@` subpatterns",
                    ));
                }

                prop_params.push(ComponentPropParam {
                    ident: ident.clone(),
                    mutability: *mutability,
                    ty: (*pat_type.ty).clone(),
                    attrs: pat_type.attrs.clone(),
                });
            }
        }
    }

    // Build synthetic `DeriveInput` for `<Component>Props` so we reuse the exact typestate
    // builder and `#[prop(...)]` parser from `#[derive(Props)]`.
    let props_has_generics = has_generics && !prop_params.is_empty();
    let props_doc = format!("Properties for the [`{comp_ident}`] functional component.");
    let props_struct_tokens: TokenStream = if prop_params.is_empty() {
        quote! {
            #[doc = #props_doc]
            #vis struct #props_ident;
        }
    } else {
        let field_defs = prop_params.iter().map(|p| {
            let attrs = &p.attrs;
            let ident = &p.ident;
            let ty = &p.ty;
            quote! {
                #(#attrs)*
                pub #ident: #ty
            }
        });
        quote! {
            #[doc = #props_doc]
            #vis struct #props_ident #generics #where_clause {
                #(#field_defs,)*
            }
        }
    };

    let props_derive_input: DeriveInput = syn::parse2(props_struct_tokens)?;
    let props_builder_and_trait = if has_generics && prop_params.is_empty() {
        crate::props::expand_derive_props(props_derive_input)?
    } else {
        expand_component_props(&props_derive_input, comp_ident)?
    };

    // Strip `#[prop(...)]` attributes from the emitted `<Component>Props` struct definition
    // so Rust does not complain about unregistered `#[prop]` attributes on the plain struct.
    let props_struct_def: TokenStream = if prop_params.is_empty() {
        quote! {
            #[doc = #props_doc]
            #[derive(::core::marker::Copy, ::core::clone::Clone, ::core::default::Default, ::core::cmp::Eq, ::core::cmp::PartialEq)]
            #vis struct #props_ident;
        }
    } else {
        let clean_fields = prop_params.iter().map(|p| {
            let clean_attrs = p.attrs.iter().filter(|a| !a.path().is_ident("prop"));
            let ident = &p.ident;
            let ty = &p.ty;
            quote! {
                #(#clean_attrs)*
                pub #ident: #ty
            }
        });
        quote! {
            #[doc = #props_doc]
            #vis struct #props_ident #generics #where_clause {
                #(#clean_fields,)*
            }
        }
    };

    // Generate the zero-sized component state struct.
    let (comp_struct_def, comp_construct_expr) = if has_generics {
        let marker_ty = build_phantom_tuple(generics);
        (
            quote! {
                #(#comp_attrs)*
                #[allow(non_camel_case_types)]
                #vis struct #comp_ident #generics (
                    ::core::marker::PhantomData<fn() -> #marker_ty>,
                ) #where_clause;
            },
            quote!(Self(::core::marker::PhantomData)),
        )
    } else {
        (
            quote! {
                #(#comp_attrs)*
                #[allow(non_camel_case_types)]
                #[derive(::core::marker::Copy, ::core::clone::Clone, ::core::default::Default, ::core::cmp::Eq, ::core::cmp::PartialEq)]
                #vis struct #comp_ident;
            },
            quote!(Self),
        )
    };

    // Compute `builder()` return type arguments (all required fields start Unset).
    let unset_ident = format_ident!("__{}BuilderUnset", props_ident);
    let required_count = prop_params
        .iter()
        .filter(|p| !p.attrs.iter().any(|a| a.path().is_ident("prop")))
        .count();
    let builder_ret_ty_args = {
        let mut args: Vec<TokenStream> = Vec::new();
        if props_has_generics {
            for param in &generics.params {
                match param {
                    GenericParam::Lifetime(lt) => {
                        let l = &lt.lifetime;
                        args.push(quote!(#l));
                    }
                    GenericParam::Type(tp) => {
                        let i = &tp.ident;
                        args.push(quote!(#i));
                    }
                    GenericParam::Const(cp) => {
                        let i = &cp.ident;
                        args.push(quote!(#i));
                    }
                }
            }
        }
        for _ in 0..required_count {
            args.push(quote!(#unset_ident));
        }
        if args.is_empty() {
            quote!()
        } else {
            quote!(<#(#args),*>)
        }
    };

    // Build `where` clause for `impl Component` adding `'static` bounds on generic params.
    let mut comp_generics = generics.clone();
    {
        let where_predicates = comp_generics.make_where_clause();
        for param in &generics.params {
            match param {
                GenericParam::Type(tp) => {
                    let ident = &tp.ident;
                    where_predicates
                        .predicates
                        .push(parse_quote!(#ident: 'static));
                }
                GenericParam::Lifetime(lt) => {
                    let lifetime = &lt.lifetime;
                    where_predicates
                        .predicates
                        .push(parse_quote!(#lifetime: 'static));
                }
                GenericParam::Const(_) => {}
            }
        }
    }
    let (comp_impl_generics, comp_ty_generics, comp_where_clause) = comp_generics.split_for_impl();

    // Unpack prop fields and optional RenderContext inside `Component::render`.
    let unpack_props = prop_params.iter().map(|p| {
        let ident = &p.ident;
        let mutability = &p.mutability;
        let ty = &p.ty;
        quote! {
            #[allow(clippy::clone_on_copy)]
            let #mutability #ident: #ty = ::core::clone::Clone::clone(&__nyrui_props.#ident);
        }
    });

    let bind_ctx = match ctx_param {
        Some(RenderCtxParam { pat }) => quote!(let #pat = __nyrui_ctx;),
        None => quote!(let _ = __nyrui_ctx;),
    };

    let body = &item.block;
    let builder_fn_doc =
        format!("Creates a new [`{builder_ident}`] for constructing `{comp_ident}`.");

    let comp_debug_impl = quote! {
        #[automatically_derived]
        impl #impl_generics ::core::fmt::Debug for #comp_ident #ty_generics #where_clause {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str(::core::stringify!(#comp_ident))
            }
        }
    };

    let (props_debug_impl_generics, props_debug_ty_generics, props_debug_where) =
        if props_has_generics {
            (
                quote!(#impl_generics),
                quote!(#ty_generics),
                quote!(#where_clause),
            )
        } else {
            (quote!(), quote!(), quote!())
        };

    let props_debug_impl = quote! {
        #[automatically_derived]
        impl #props_debug_impl_generics ::core::fmt::Debug
            for #props_ident #props_debug_ty_generics
            #props_debug_where
        {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.debug_struct(::core::stringify!(#props_ident)).finish_non_exhaustive()
            }
        }
    };

    let comp_props_assoc_ty = if props_has_generics {
        quote!(#props_ident #comp_ty_generics)
    } else {
        quote!(#props_ident)
    };

    let core = crate::crate_path::nyrui_core();
    let expanded = quote! {
        #comp_struct_def

        #comp_debug_impl

        #props_struct_def

        #props_debug_impl

        #props_builder_and_trait

        impl #impl_generics #comp_ident #ty_generics #where_clause {
            #[doc = #builder_fn_doc]
            #[inline]
            #[must_use]
            #vis fn builder() -> #builder_ident #builder_ret_ty_args {
                #props_ident::builder()
            }

            #[doc = #builder_fn_doc]
            #[allow(clippy::new_ret_no_self)]
            #[inline]
            #[must_use]
            #vis fn new() -> #builder_ident #builder_ret_ty_args {
                #props_ident::builder()
            }
        }

        #[automatically_derived]
        impl #comp_impl_generics #core::component::Component
            for #comp_ident #comp_ty_generics
            #comp_where_clause
        {
            type Props = #comp_props_assoc_ty;
            type Message = ();

            #[inline]
            fn create(
                _props: &Self::Props,
                _ctx: &mut #core::component::ComponentContext<Self>,
            ) -> Self {
                #comp_construct_expr
            }

            fn render(
                &self,
                __nyrui_props: &Self::Props,
                __nyrui_ctx: &#core::component::RenderContext<Self>,
            ) -> #core::node::UiNode {
                let _ = __nyrui_props;
                #bind_ctx
                #(#unpack_props)*
                let __nyrui_output: #ret_ty = #body;
                ::core::convert::Into::into(__nyrui_output)
            }
        }
    };

    Ok(expanded)
}

/// Returns `true` if `ty` is a shared reference to `RenderContext<...>` (any path ending in
/// `RenderContext`).
fn is_render_context_ref(ty: &Type) -> bool {
    let Type::Reference(type_ref) = ty else {
        return false;
    };
    if type_ref.mutability.is_some() {
        return false;
    }
    let elem = match type_ref.elem.as_ref() {
        Type::Group(group) => group.elem.as_ref(),
        other => other,
    };
    let Type::Path(type_path) = elem else {
        return false;
    };
    type_path.qself.is_none()
        && type_path
            .path
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "RenderContext")
}

/// Builds a tuple type mentioning all lifetime/type parameters for `PhantomData<fn() -> ...>`.
fn build_phantom_tuple(generics: &syn::Generics) -> TokenStream {
    let mut elems = Vec::new();
    for param in &generics.params {
        match param {
            GenericParam::Lifetime(lt) => {
                let l = &lt.lifetime;
                elems.push(quote!(&#l ()));
            }
            GenericParam::Type(tp) => {
                let i = &tp.ident;
                elems.push(quote!(#i));
            }
            GenericParam::Const(_) => {}
        }
    }
    quote!((#(#elems,)*))
}
