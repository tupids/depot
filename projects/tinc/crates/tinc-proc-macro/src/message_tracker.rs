use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;

/// The `#[tinc(...)]` options of a container, field or variant.
#[derive(Default)]
struct Options {
    crate_path: Option<syn::Path>,
    tagged: bool,
    enum_path: Option<syn::Path>,
    oneof: bool,
    with_non_finite_values: bool,
}

impl Options {
    fn parse<'a>(attrs: impl IntoIterator<Item = &'a syn::Attribute>) -> syn::Result<Self> {
        let mut options = Self::default();

        for attr in attrs
            .into_iter()
            .filter(|attr| attr.path().is_ident("tinc"))
        {
            attr.parse_nested_meta(|meta| {
                let path_value = |slot: &mut Option<syn::Path>| {
                    if slot.is_some() {
                        return Err(meta.error("option already set"));
                    }

                    let value: syn::LitStr = meta.value()?.parse()?;

                    *slot = Some(value.parse()?);
                    Ok(())
                };

                if meta.path.is_ident("crate") {
                    path_value(&mut options.crate_path)
                } else if meta.path.is_ident("enum") {
                    path_value(&mut options.enum_path)
                } else if meta.path.is_ident("tagged") {
                    options.tagged = true;
                    Ok(())
                } else if meta.path.is_ident("oneof") {
                    options.oneof = true;
                    Ok(())
                } else if meta.path.is_ident("with_non_finite_values") {
                    options.with_non_finite_values = true;
                    Ok(())
                } else {
                    Err(meta.error("unsupported attribute"))
                }
            })?;
        }

        Ok(options)
    }

    /// The tracker type of a field of type `ty`, after the field's options.
    fn field_tracker(
        &self,
        span: proc_macro2::Span,
        crate_path: &syn::Path,
        ty: &syn::Type,
    ) -> syn::Result<TokenStream> {
        let private = quote!(#crate_path::__private);
        let ty = match (&self.enum_path, self.oneof, self.with_non_finite_values) {
            (None, false, false) => quote!(#ty),
            (Some(enum_path), false, false) => {
                quote!(<#ty as #private::AsLeaf<#private::Enum<#enum_path>>>::Target)
            }
            (None, true, false) => quote!(<#ty as #private::OneOfHelper>::Target),
            (None, false, true) => quote!(<#ty as #private::AsLeaf<#private::NonFinite>>::Target),
            _ => {
                return Err(syn::Error::new(
                    span,
                    "enum, oneof and with_non_finite_values exclude each other",
                ));
            }
        };

        Ok(quote!(<#ty as #private::TrackerFor>::Tracker))
    }
}

pub(crate) fn derive_message_tracker(input: TokenStream) -> TokenStream {
    derive(input).unwrap_or_else(syn::Error::into_compile_error)
}

fn derive(input: TokenStream) -> syn::Result<TokenStream> {
    let input = syn::parse2::<syn::DeriveInput>(input)?;
    let opts = Options::parse(&input.attrs)?;

    if opts.with_non_finite_values || opts.oneof || opts.enum_path.is_some() {
        return Err(syn::Error::new(
            input.span(),
            "only crate and tagged apply to a container",
        ));
    }

    let crate_path = opts
        .crate_path
        .clone()
        .unwrap_or_else(|| syn::parse_quote!(::tinc));
    let ident = &input.ident;
    let tracker_ident = syn::Ident::new(&format!("{ident}Tracker"), ident.span());

    let (definition, allow_duplicates, tracker) = match &input.data {
        syn::Data::Struct(data) => {
            if opts.tagged {
                return Err(syn::Error::new(
                    ident.span(),
                    "tagged can only be used on enums",
                ));
            }

            let syn::Fields::Named(fields) = &data.fields else {
                return Err(syn::Error::new(
                    ident.span(),
                    "Tracker can only be derived for structs with named fields",
                ));
            };

            let fields = fields
                .named
                .iter()
                .map(|field| {
                    let name = &field.ident;
                    let tracker = Options::parse(&field.attrs)?.field_tracker(
                        field.span(),
                        &crate_path,
                        &field.ty,
                    )?;
                    Ok(quote!(pub #name: Option<#tracker>))
                })
                .collect::<syn::Result<Vec<_>>>()?;

            (
                quote!(#[derive(Debug, Default)] pub struct #tracker_ident { #(#fields),* }),
                quote!(true),
                quote!(#crate_path::__private::StructTracker<#tracker_ident>),
            )
        }
        syn::Data::Enum(data) => {
            let variants = data
                .variants
                .iter()
                .map(|variant| {
                    let syn::Fields::Unnamed(fields) = &variant.fields else {
                        return Err(syn::Error::new(
                            variant.span(),
                            "Tracker variants need one unnamed field",
                        ));
                    };

                    let [field] = fields.unnamed.iter().collect::<Vec<_>>()[..] else {
                        return Err(syn::Error::new(
                            variant.span(),
                            "Tracker variants need one unnamed field",
                        ));
                    };

                    let opts = Options::parse(variant.attrs.iter().chain(&field.attrs))?;

                    if opts.oneof {
                        return Err(syn::Error::new(
                            variant.span(),
                            "oneof can only be used on struct fields",
                        ));
                    }

                    let name = &variant.ident;
                    let tracker = opts.field_tracker(variant.span(), &crate_path, &field.ty)?;

                    Ok((quote!(#name(#tracker)), name))
                })
                .collect::<syn::Result<Vec<_>>>()?;

            let (variants, names): (Vec<_>, Vec<_>) = variants.into_iter().unzip();
            let tracker = if opts.tagged {
                quote!(#crate_path::__private::TaggedOneOfTracker<#tracker_ident>)
            } else {
                quote!(#crate_path::__private::OneOfTracker<#tracker_ident>)
            };

            (
                quote!(#[derive(Debug)] pub enum #tracker_ident { #(#variants),* }),
                quote!(match self { #(Self::#names(v) => v.allow_duplicates()),* }),
                tracker,
            )
        }
        syn::Data::Union(_) => {
            return Err(syn::Error::new(
                input.span(),
                "Tracker can only be derived for structs or enums",
            ));
        }
    };

    Ok(quote! {
        #[allow(clippy::all, dead_code, unused_imports, unused_variables, unused_parens)]
        const _: () = {
            #definition

            impl #crate_path::__private::Tracker for #tracker_ident {
                type Target = #ident;

                #[inline(always)]
                fn allow_duplicates(&self) -> bool {
                    #allow_duplicates
                }
            }

            impl #crate_path::__private::TrackerFor for #ident {
                type Tracker = #tracker;
            }
        };
    })
}
