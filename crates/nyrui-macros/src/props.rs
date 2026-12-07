//! Implementation of `#[derive(Props)]` with typestate builder generation (**RFC-0001 §5.2**).

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Attribute, Data, DeriveInput, Expr, Field, Fields, GenericArgument, GenericParam, Ident,
    PathArguments, Result, Token, Type, parse_quote, spanned::Spanned,
};

/// Parsed classification of a struct field's `#[prop(...)]` attributes.
enum PropKind {
    /// Required property enforced at compile time via builder typestate.
    Required,
    /// Optional property defaulting via `Default::default()`.
    Default,
    /// Optional property defaulting via a custom expression evaluated lazily in `build()`.
    DefaultExpr(Expr),
    /// Optional property marked `#[prop(optional)]`.
    ///
    /// If the field type is `Option<Inner>`, `inner_ty` holds `Some(Inner)` so the primary
    /// setter accepts `impl Into<Inner>` and wraps in `Some(...)`, while a companion
    /// `<field>_opt` setter accepts `Option<impl Into<Inner>>`. Otherwise falls back to
    /// `Default::default()`.
    Optional { inner_ty: Option<Type> },
}

struct ParsedField {
    ident: Ident,
    ty: Type,
    kind: PropKind,
    doc_attrs: Vec<Attribute>,
}

pub fn expand_derive_props(input: DeriveInput) -> Result<TokenStream> {
    expand_props_impl(&input, true, None)
}

/// Generates the typestate builder, `Props` impl (with per-field `PartialEq` specialization),
/// and `into_node()` / `into_descriptor()` convenience methods for a `#[component]` props struct.
pub fn expand_component_props(input: &DeriveInput, component_ident: &Ident) -> Result<TokenStream> {
    expand_props_impl(input, false, Some(component_ident))
}

fn expand_props_impl(
    input: &DeriveInput,
    use_struct_partial_eq: bool,
    component_ident: Option<&Ident>,
) -> Result<TokenStream> {
    let struct_ident = &input.ident;
    let vis = &input.vis;
    let generics = &input.generics;

    let (is_unit_struct, fields) = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => {
                let mut parsed = Vec::with_capacity(named.named.len());
                for field in &named.named {
                    parsed.push(parse_field(field)?);
                }
                (false, parsed)
            }
            Fields::Unit => (true, Vec::new()),
            Fields::Unnamed(unnamed) => {
                return Err(syn::Error::new_spanned(
                    unnamed,
                    "`#[derive(Props)]` only supports structs with named fields or unit structs",
                ));
            }
        },
        Data::Enum(data) => {
            return Err(syn::Error::new_spanned(
                data.enum_token,
                "`#[derive(Props)]` cannot be derived on enums",
            ));
        }
        Data::Union(data) => {
            return Err(syn::Error::new_spanned(
                data.union_token,
                "`#[derive(Props)]` cannot be derived on unions",
            ));
        }
    };

    let builder_ident = format_ident!("{}Builder", struct_ident);
    let unset_ident = format_ident!("__{}BuilderUnset", struct_ident);

    // Split original generics for impls and strip type defaults for combined builder generics.
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let has_orig_generics = !generics.params.is_empty();

    let mut orig_def_params: Vec<GenericParam> = Vec::with_capacity(generics.params.len());
    let mut orig_impl_params: Vec<GenericParam> = Vec::with_capacity(generics.params.len());
    let mut orig_ty_args: Vec<TokenStream> = Vec::with_capacity(generics.params.len());

    for param in &generics.params {
        match param {
            GenericParam::Lifetime(lt) => {
                orig_def_params.push(GenericParam::Lifetime(lt.clone()));
                orig_impl_params.push(GenericParam::Lifetime(lt.clone()));
                let lifetime = &lt.lifetime;
                orig_ty_args.push(quote!(#lifetime));
            }
            GenericParam::Type(tp) => {
                let mut stripped = tp.clone();
                stripped.eq_token = None;
                stripped.default = None;
                orig_def_params.push(GenericParam::Type(stripped.clone()));
                orig_impl_params.push(GenericParam::Type(stripped));
                let ident = &tp.ident;
                orig_ty_args.push(quote!(#ident));
            }
            GenericParam::Const(cp) => {
                let mut stripped = cp.clone();
                stripped.eq_token = None;
                stripped.default = None;
                orig_def_params.push(GenericParam::Const(stripped.clone()));
                orig_impl_params.push(GenericParam::Const(stripped));
                let ident = &cp.ident;
                orig_ty_args.push(quote!(#ident));
            }
        }
    }

    // Collect required field indices and synthesize unique typestate parameter names.
    let mut required_indices: Vec<usize> = Vec::new();
    let mut state_params: Vec<Ident> = Vec::new();
    let mut required_tys: Vec<&Type> = Vec::new();

    for (idx, field) in fields.iter().enumerate() {
        if matches!(field.kind, PropKind::Required) {
            let state_ident = format_ident!("__NyruiState{}", required_indices.len());
            required_indices.push(idx);
            state_params.push(state_ident);
            required_tys.push(&field.ty);
        }
    }

    let unset_marker_def = if required_indices.is_empty() {
        quote!()
    } else {
        quote! {
            #[doc(hidden)]
            #[derive(::core::marker::Copy, ::core::clone::Clone, ::core::default::Default)]
            #vis struct #unset_ident;

            #[automatically_derived]
            impl ::core::fmt::Debug for #unset_ident {
                fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    f.write_str("Unset")
                }
            }
        }
    };

    // Builder struct generic parameter list: `<OrigParams..., __NyruiState0 = Unset, ...>`
    let builder_def_generics = {
        let state_defs = state_params
            .iter()
            .map(|sp| quote!(#sp = #unset_ident))
            .collect::<Vec<_>>();
        let mut all = Vec::with_capacity(orig_def_params.len() + state_defs.len());
        for p in &orig_def_params {
            all.push(quote!(#p));
        }
        all.extend(state_defs);
        if all.is_empty() {
            quote!()
        } else {
            quote!(<#(#all),*>)
        }
    };

    // Builder impl generic params & args for setter methods (polymorphic over all state params).
    let (builder_poly_impl_generics, builder_poly_ty_args) = {
        let mut impl_list = Vec::with_capacity(orig_impl_params.len() + state_params.len());
        let mut arg_list = Vec::with_capacity(orig_ty_args.len() + state_params.len());
        for p in &orig_impl_params {
            impl_list.push(quote!(#p));
        }
        for a in &orig_ty_args {
            arg_list.push(a.clone());
        }
        for sp in &state_params {
            impl_list.push(quote!(#sp));
            arg_list.push(quote!(#sp));
        }
        if impl_list.is_empty() {
            (quote!(), quote!())
        } else {
            (quote!(<#(#impl_list),*>), quote!(<#(#arg_list),*>))
        }
    };

    // Builder type arguments when all required fields are Unset (returned by `Struct::builder()`).
    let builder_unset_ty_args = {
        let mut args = orig_ty_args.clone();
        for _ in &required_indices {
            args.push(quote!(#unset_ident));
        }
        if args.is_empty() {
            quote!()
        } else {
            quote!(<#(#args),*>)
        }
    };

    // Builder type arguments when all required fields are Set (the only type that exposes `build()`).
    let builder_ready_ty_args = {
        let mut args = orig_ty_args.clone();
        for ty in &required_tys {
            args.push(quote!(#ty));
        }
        if args.is_empty() {
            quote!()
        } else {
            quote!(<#(#args),*>)
        }
    };

    // Builder struct fields & initializers.
    let mut builder_field_defs = Vec::with_capacity(fields.len() + 1);
    let mut builder_field_inits = Vec::with_capacity(fields.len() + 1);

    let mut req_cursor = 0usize;
    for field in &fields {
        let ident = &field.ident;
        let ty = &field.ty;
        match &field.kind {
            PropKind::Required => {
                let sp = &state_params[req_cursor];
                req_cursor += 1;
                builder_field_defs.push(quote!(#ident: #sp));
                builder_field_inits.push(quote!(#ident: #unset_ident));
            }
            PropKind::Default | PropKind::DefaultExpr(_) => {
                builder_field_defs.push(quote!(#ident: ::core::option::Option<#ty>));
                builder_field_inits.push(quote!(#ident: ::core::option::Option::None));
            }
            PropKind::Optional { inner_ty } => {
                let stored_ty = inner_ty.as_ref().unwrap_or(ty);
                builder_field_defs.push(quote!(#ident: ::core::option::Option<#stored_ty>));
                builder_field_inits.push(quote!(#ident: ::core::option::Option::None));
            }
        }
    }

    if has_orig_generics {
        builder_field_defs.push(quote!(
            __nyrui_marker: ::core::marker::PhantomData<fn() -> #struct_ident #ty_generics>
        ));
        builder_field_inits.push(quote!(__nyrui_marker: ::core::marker::PhantomData));
    }

    // Setter methods on the polymorphic builder impl.
    let mut setter_methods = Vec::with_capacity(fields.len() + 4);
    let mut req_pos = 0usize;

    for (idx, field) in fields.iter().enumerate() {
        let ident = &field.ident;
        let ty = &field.ty;
        let docs = &field.doc_attrs;

        match &field.kind {
            PropKind::Required => {
                let my_req_pos = req_pos;
                req_pos += 1;

                // Return type replaces `state_params[my_req_pos]` with concrete `#ty`.
                let mut ret_args = orig_ty_args.clone();
                for (j, sp) in state_params.iter().enumerate() {
                    if j == my_req_pos {
                        ret_args.push(quote!(#ty));
                    } else {
                        ret_args.push(quote!(#sp));
                    }
                }
                let ret_ty_args = quote!(<#(#ret_args),*>);

                let mut move_fields = Vec::with_capacity(fields.len() + 1);
                for (other_idx, other_field) in fields.iter().enumerate() {
                    let other_ident = &other_field.ident;
                    if other_idx == idx {
                        move_fields.push(quote!(#other_ident: ::core::convert::Into::into(value)));
                    } else {
                        move_fields.push(quote!(#other_ident: self.#other_ident));
                    }
                }
                if has_orig_generics {
                    move_fields.push(quote!(__nyrui_marker: self.__nyrui_marker));
                }

                setter_methods.push(quote! {
                    #(#docs)*
                    #[inline]
                    #[must_use]
                    #vis fn #ident(
                        self,
                        value: impl ::core::convert::Into<#ty>,
                    ) -> #builder_ident #ret_ty_args {
                        #builder_ident {
                            #(#move_fields,)*
                        }
                    }
                });
            }
            PropKind::Default | PropKind::DefaultExpr(_) => {
                setter_methods.push(quote! {
                    #(#docs)*
                    #[inline]
                    #[must_use]
                    #vis fn #ident(mut self, value: impl ::core::convert::Into<#ty>) -> Self {
                        self.#ident = ::core::option::Option::Some(::core::convert::Into::into(value));
                        self
                    }
                });
            }
            PropKind::Optional {
                inner_ty: Some(inner),
            } => {
                let opt_ident = format_ident!("{}_opt", ident.to_string().trim_start_matches("r#"));
                setter_methods.push(quote! {
                    #(#docs)*
                    #[inline]
                    #[must_use]
                    #vis fn #ident(mut self, value: impl ::core::convert::Into<#inner>) -> Self {
                        self.#ident = ::core::option::Option::Some(::core::convert::Into::into(value));
                        self
                    }

                    #(#docs)*
                    #[inline]
                    #[must_use]
                    #vis fn #opt_ident<__NyruiOptValue: ::core::convert::Into<#inner>>(
                        mut self,
                        value: ::core::option::Option<__NyruiOptValue>,
                    ) -> Self {
                        self.#ident = value.map(::core::convert::Into::into);
                        self
                    }
                });
            }
            PropKind::Optional { inner_ty: None } => {
                setter_methods.push(quote! {
                    #(#docs)*
                    #[inline]
                    #[must_use]
                    #vis fn #ident(mut self, value: impl ::core::convert::Into<#ty>) -> Self {
                        self.#ident = ::core::option::Option::Some(::core::convert::Into::into(value));
                        self
                    }
                });
            }
        }
    }

    // Build method body constructing the final Props struct.
    let build_expr = if is_unit_struct {
        quote!(#struct_ident)
    } else {
        let mut build_fields = Vec::with_capacity(fields.len());
        for field in &fields {
            let ident = &field.ident;
            match &field.kind {
                PropKind::Required => {
                    build_fields.push(quote!(#ident: self.#ident));
                }
                PropKind::Default | PropKind::Optional { inner_ty: None } => {
                    build_fields.push(quote! {
                        #ident: match self.#ident {
                            ::core::option::Option::Some(__v) => __v,
                            ::core::option::Option::None => ::core::default::Default::default(),
                        }
                    });
                }
                PropKind::DefaultExpr(expr) => {
                    build_fields.push(quote! {
                        #ident: match self.#ident {
                            ::core::option::Option::Some(__v) => __v,
                            ::core::option::Option::None => #expr,
                        }
                    });
                }
                PropKind::Optional { inner_ty: Some(_) } => {
                    build_fields.push(quote!(#ident: self.#ident));
                }
            }
        }
        quote! {
            #struct_ident {
                #(#build_fields,)*
            }
        }
    };

    // Implement `Default` on the builder when there are no required fields.
    let builder_default_impl = if required_indices.is_empty() {
        quote! {
            #[automatically_derived]
            impl #impl_generics ::core::default::Default for #builder_ident #builder_unset_ty_args #where_clause {
                #[inline]
                fn default() -> Self {
                    #struct_ident::builder()
                }
            }
        }
    } else {
        quote!()
    };

    // Build `where` clause for `impl Props` adding `'static` bounds on generic params.
    let mut props_generics = generics.clone();
    {
        let where_predicates = props_generics.make_where_clause();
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
    let (props_impl_generics, props_ty_generics, props_where_clause) =
        props_generics.split_for_impl();

    let builder_doc = format!(
        "Typestate builder for [`{struct_ident}`] enforcing required properties at compile time."
    );
    let builder_fn_doc =
        format!("Creates a new [`{builder_ident}`] for constructing `{struct_ident}`.");
    let build_fn_doc = format!("Consumes the builder and constructs a validated `{struct_ident}`.");

    let (component_builder_extras, component_builder_from_impl) = if let Some(comp_ident) =
        component_ident
    {
        let into_node_doc =
            format!("Builds `{struct_ident}` and wraps `{comp_ident}` into a `UiNode`.");
        let into_desc_doc = format!(
            "Builds `{struct_ident}` and wraps `{comp_ident}` into a `ComponentDescriptor`."
        );

        let mut from_generics = generics.clone();
        from_generics.make_where_clause().predicates.push(parse_quote!(
                #comp_ident #ty_generics: ::nyrui_core::component::Component<Props = #struct_ident #ty_generics>
            ));
        let (from_impl_generics, _, from_where_clause) = from_generics.split_for_impl();

        (
            quote! {
                #[doc = #into_node_doc]
                #[inline]
                #[must_use]
                #vis fn into_node(self) -> ::nyrui_core::node::UiNode
                where
                    #comp_ident #ty_generics: ::nyrui_core::component::Component<Props = #struct_ident #ty_generics>,
                {
                    ::nyrui_core::node::UiNode::component_of::<#comp_ident #ty_generics>(self.build())
                }

                #[doc = #into_desc_doc]
                #[inline]
                #[must_use]
                #vis fn into_descriptor(self) -> ::nyrui_core::node::ComponentDescriptor
                where
                    #comp_ident #ty_generics: ::nyrui_core::component::Component<Props = #struct_ident #ty_generics>,
                {
                    ::nyrui_core::node::ComponentDescriptor::of::<#comp_ident #ty_generics>(
                        self.build(),
                        ::nyrui_core::id::NodeKey::positional(0, 0),
                    )
                }
            },
            quote! {
                #[automatically_derived]
                impl #from_impl_generics ::core::convert::From<#builder_ident #builder_ready_ty_args>
                    for ::nyrui_core::node::UiNode
                    #from_where_clause
                {
                    #[inline]
                    fn from(builder: #builder_ident #builder_ready_ty_args) -> Self {
                        builder.into_node()
                    }
                }
            },
        )
    } else {
        (quote!(), quote!())
    };

    let props_eq_body = if use_struct_partial_eq {
        quote! {
            #[allow(dead_code)]
            trait __NyruiPropsEqFallback {
                #[inline]
                fn __nyrui_props_eq(&self) -> bool {
                    false
                }
            }
            impl<__T: ?Sized> __NyruiPropsEqFallback for &__T {}

            #[allow(dead_code)]
            struct __NyruiPropsEqPair<'__a, __T: ?Sized>(&'__a __T, &'__a __T);
            #[allow(dead_code)]
            impl<__T: ::core::cmp::PartialEq + ?Sized> __NyruiPropsEqPair<'_, __T> {
                #[inline]
                fn __nyrui_props_eq(&self) -> bool {
                    self.0 == self.1
                }
            }

            let __pair = __NyruiPropsEqPair(self, other);
            (&__pair).__nyrui_props_eq()
        }
    } else if fields.is_empty() {
        quote! {
            let _ = other;
            true
        }
    } else {
        let field_checks = fields.iter().map(|field| {
            let ident = &field.ident;
            quote! {
                {
                    let __pair = __NyruiPropsEqPair(&self.#ident, &other.#ident);
                    (&__pair).__nyrui_props_eq()
                }
            }
        });
        quote! {
            #[allow(dead_code)]
            trait __NyruiPropsEqFallback {
                #[inline]
                fn __nyrui_props_eq(&self) -> bool {
                    false
                }
            }
            impl<__T: ?Sized> __NyruiPropsEqFallback for &__T {}

            #[allow(dead_code)]
            struct __NyruiPropsEqPair<'__a, __T: ?Sized>(&'__a __T, &'__a __T);
            #[allow(dead_code)]
            impl<__T: ::core::cmp::PartialEq + ?Sized> __NyruiPropsEqPair<'_, __T> {
                #[inline]
                fn __nyrui_props_eq(&self) -> bool {
                    self.0 == self.1
                }
            }

            true #(&& #field_checks)*
        }
    };

    let expanded = quote! {
        #unset_marker_def

        #[doc = #builder_doc]
        #vis struct #builder_ident #builder_def_generics #where_clause {
            #(#builder_field_defs,)*
        }

        #[automatically_derived]
        impl #builder_poly_impl_generics ::core::fmt::Debug
            for #builder_ident #builder_poly_ty_args
            #where_clause
        {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.debug_struct(::core::stringify!(#builder_ident)).finish_non_exhaustive()
            }
        }

        #builder_default_impl

        impl #impl_generics #struct_ident #ty_generics #where_clause {
            #[doc = #builder_fn_doc]
            #[inline]
            #[must_use]
            #vis fn builder() -> #builder_ident #builder_unset_ty_args {
                #builder_ident {
                    #(#builder_field_inits,)*
                }
            }
        }

        impl #builder_poly_impl_generics #builder_ident #builder_poly_ty_args #where_clause {
            #(#setter_methods)*
        }

        impl #impl_generics #builder_ident #builder_ready_ty_args #where_clause {
            #[doc = #build_fn_doc]
            #[inline]
            #[must_use]
            #vis fn build(self) -> #struct_ident #ty_generics {
                #build_expr
            }

            #component_builder_extras
        }

        #component_builder_from_impl

        #[automatically_derived]
        impl #props_impl_generics ::nyrui_core::props::Props
            for #struct_ident #props_ty_generics
            #props_where_clause
        {
            #[inline]
            fn props_eq(&self, other: &Self) -> bool {
                #props_eq_body
            }
        }
    };

    Ok(expanded)
}

fn parse_field(field: &Field) -> Result<ParsedField> {
    let ident = field
        .ident
        .clone()
        .ok_or_else(|| syn::Error::new(field.span(), "expected named field"))?;
    let ty = field.ty.clone();

    let mut kind: Option<PropKind> = None;
    let mut doc_attrs = Vec::new();

    for attr in &field.attrs {
        if attr.path().is_ident("doc") {
            doc_attrs.push(attr.clone());
            continue;
        }
        if !attr.path().is_ident("prop") {
            continue;
        }

        let mut saw_any = false;
        attr.parse_nested_meta(|meta| {
            saw_any = true;
            if meta.path.is_ident("default") {
                if kind.is_some() {
                    return Err(meta.error("duplicate or conflicting `#[prop(...)]` attribute"));
                }
                if meta.input.peek(Token![=]) {
                    let value = meta.value()?;
                    let expr: Expr = value.parse()?;
                    kind = Some(PropKind::DefaultExpr(expr));
                } else {
                    kind = Some(PropKind::Default);
                }
                Ok(())
            } else if meta.path.is_ident("optional") {
                if kind.is_some() {
                    return Err(meta.error("duplicate or conflicting `#[prop(...)]` attribute"));
                }
                if meta.input.peek(Token![=]) {
                    return Err(meta.error("`#[prop(optional)]` does not take a value"));
                }
                let inner_ty = extract_option_inner(&ty);
                kind = Some(PropKind::Optional { inner_ty });
                Ok(())
            } else {
                Err(meta.error(
                    "unknown `#[prop(...)]` attribute; expected `default`, `default = <expr>`, or `optional`",
                ))
            }
        })?;

        if !saw_any {
            return Err(syn::Error::new_spanned(
                attr,
                "empty `#[prop()]` attribute; expected `default`, `default = <expr>`, or `optional`",
            ));
        }
    }

    Ok(ParsedField {
        ident,
        ty,
        kind: kind.unwrap_or(PropKind::Required),
        doc_attrs,
    })
}

/// Extracts `T` from `Option<T>`, `option::Option<T>`, `core::option::Option<T>`,
/// or `std::option::Option<T>`.
fn extract_option_inner(ty: &Type) -> Option<Type> {
    let ty = match ty {
        Type::Group(group) => &*group.elem,
        other => other,
    };

    let Type::Path(type_path) = ty else {
        return None;
    };
    if type_path.qself.is_some() {
        return None;
    }

    let segments = &type_path.path.segments;
    let is_option_path = match segments.len() {
        1 => segments[0].ident == "Option",
        2 => segments[0].ident == "option" && segments[1].ident == "Option",
        3 => {
            (segments[0].ident == "core" || segments[0].ident == "std")
                && segments[1].ident == "option"
                && segments[2].ident == "Option"
        }
        _ => false,
    };
    if !is_option_path {
        return None;
    }

    let last = segments.last()?;
    let PathArguments::AngleBracketed(angle) = &last.arguments else {
        return None;
    };
    if angle.args.len() != 1 {
        return None;
    }

    match angle.args.first()? {
        GenericArgument::Type(inner) => Some(inner.clone()),
        _ => None,
    }
}
