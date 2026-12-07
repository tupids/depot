use anyhow::Context;
use indexmap::IndexMap;
use openapi::{BodyMethod, GeneratedBody, GeneratedParams, InputGenerator, OutputGenerator};
use openapiv3_1::HttpMethod;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Ident, parse_quote};

use crate::pb::http_endpoint_options;

use super::Package;
use super::utils::{field_ident_from_str, type_ident_from_str};
use crate::types::{
    Comments, ProtoPath, ProtoService, ProtoServiceMethod, ProtoServiceMethodEndpoint,
    ProtoServiceMethodIo, ProtoTypeRegistry, ProtoValueType,
};

mod openapi;

/// The axum handler of one endpoint, and its route and OpenAPI operation.
struct GeneratedMethod {
    handler: proc_macro2::TokenStream,
    route: proc_macro2::TokenStream,
    path: String,
    openapi: openapiv3_1::path::PathItem,
}

/// Names shared by the items generated for one service.
struct ServiceNames<'a> {
    name: &'a str,
    package: &'a str,
    server_module: Ident,
    service_trait: Ident,
    tinc_struct: Ident,
}

fn generate_method(
    names: &ServiceNames,
    function_name: &Ident,
    service: &ProtoService,
    (method_name, method): (&str, &ProtoServiceMethod),
    endpoint: &ProtoServiceMethodEndpoint,
    types: &ProtoTypeRegistry,
    components: &mut openapiv3_1::Components,
) -> anyhow::Result<GeneratedMethod> {
    use http_endpoint_options::Method;
    use http_endpoint_options::{request as req, response as res};

    let (http_method, path) = match &endpoint.method {
        Method::Get(path) => (HttpMethod::Get, path),
        Method::Post(path) => (HttpMethod::Post, path),
        Method::Put(path) => (HttpMethod::Put, path),
        Method::Delete(path) => (HttpMethod::Delete, path),
        Method::Patch(path) => (HttpMethod::Patch, path),
    };

    let prefix = service
        .options
        .prefix
        .as_deref()
        .map(|p| p.trim_matches('/'));
    let full_path = match (path.trim_matches('/'), prefix) {
        ("", Some(prefix)) => format!("/{prefix}"),
        (path, None | Some("")) => format!("/{path}"),
        (path, Some(prefix)) => format!("/{prefix}/{path}"),
    };

    let mut openapi = openapiv3_1::path::Operation::new();

    openapi.tag(names.name);

    let mut input = InputGenerator::new(
        types,
        components,
        names.package,
        method.input.value_type().clone(),
    );
    let GeneratedParams {
        tokens: path_tokens,
        params,
    } = input.generate_path_parameter(full_path.trim_end_matches('/'))?;
    openapi.parameters(params);

    let request = endpoint
        .request
        .as_ref()
        .and_then(|req| req.mode.clone())
        .unwrap_or_else(|| match http_method {
            HttpMethod::Get | HttpMethod::Delete => req::Mode::Query(req::QueryParams::default()),
            _ => req::Mode::Json(req::JsonBody::default()),
        });

    let (body_method, field, content_type_field) = match request {
        req::Mode::Query(req::QueryParams { field }) => {
            let GeneratedParams { tokens, params } =
                input.generate_query_parameter(field.as_deref())?;
            openapi.parameters(params);
            (None, tokens, None)
        }

        req::Mode::Binary(req::BinaryBody {
            field,
            content_type_accepts,
            content_type_field,
        }) => (
            Some((BodyMethod::Binary(content_type_accepts), field)),
            TokenStream::new(),
            content_type_field,
        ),
        req::Mode::Json(req::JsonBody { field }) => {
            (Some((BodyMethod::Json, field)), TokenStream::new(), None)
        }
        req::Mode::Text(req::TextBody { field }) => {
            (Some((BodyMethod::Text, field)), TokenStream::new(), None)
        }
    };

    let request_tokens = match body_method {
        Some((body_method, field)) => {
            let GeneratedBody { tokens, body } = input.generate_body(
                &method.cel,
                body_method,
                field.as_deref(),
                content_type_field.as_deref(),
            )?;
            openapi.request_body = Some(body);
            tokens
        }
        None => field,
    };

    let ProtoServiceMethodIo::Single(input_ty) = &method.input else {
        anyhow::bail!("currently streaming is not supported by tinc methods.")
    };

    let input_path = types.resolve_rust_path(names.package, input_ty.proto_path());

    let response = endpoint
        .response
        .as_ref()
        .and_then(|resp| resp.mode.clone())
        .unwrap_or_else(|| res::Mode::Json(res::Json::default()));
    let (body_method, field, content_type_field) = match response {
        res::Mode::Binary(res::Binary {
            field,
            content_type_accepts,
            content_type_field,
        }) => (
            BodyMethod::Binary(content_type_accepts),
            field,
            content_type_field,
        ),
        res::Mode::Json(res::Json { field }) => (BodyMethod::Json, field, None),
        res::Mode::Text(res::Text { field }) => (BodyMethod::Text, field, None),
    };

    let mut output = OutputGenerator::new(types, components, method.output.value_type().clone());
    let GeneratedBody {
        body: response,
        tokens: response_tokens,
    } = output.generate_body(body_method, field.as_deref(), content_type_field.as_deref())?;
    openapi.response("200", response);

    let validate = matches!(method.input.value_type(), ProtoValueType::Message(_)).then(|| {
        quote! {
            if let Err(err) = ::tinc::__private::TincValidate::validate_http(&target, state, &tracker) {
                return err;
            }
        }
    });

    let ServiceNames {
        server_module,
        service_trait,
        tinc_struct,
        ..
    } = names;
    let service_method = field_ident_from_str(method_name);
    let handler = quote! {
        #[allow(non_snake_case, unused_mut, dead_code, unused_variables, unused_parens)]
        async fn #function_name<T>(
            ::tinc::reexports::axum::extract::State(service): ::tinc::reexports::axum::extract::State<#tinc_struct<T>>,
            request: ::tinc::reexports::axum::extract::Request,
        ) -> ::tinc::reexports::axum::response::Response
        where
            T: super::#server_module::#service_trait,
        {
            let (mut parts, body) = ::tinc::reexports::axum::RequestExt::with_limited_body(request).into_parts();
            let mut state = ::tinc::__private::TrackerSharedState::default();
            let mut tracker = <<#input_path as ::tinc::__private::TrackerFor>::Tracker as ::core::default::Default>::default();
            let mut target = <#input_path as ::core::default::Default>::default();

            #path_tokens
            #request_tokens
            #validate

            let request = ::tinc::reexports::tonic::Request::from_parts(
                ::tinc::reexports::tonic::metadata::MetadataMap::from_headers(parts.headers),
                parts.extensions,
                target,
            );

            let (metadata, response, extensions) = match service.inner.#service_method(request).await {
                ::core::result::Result::Ok(response) => response.into_parts(),
                ::core::result::Result::Err(status) => return ::tinc::__private::handle_tonic_status(&status),
            };

            let mut response = {
                let mut builder = ::tinc::reexports::http::Response::builder();

                match #response_tokens {
                    ::core::result::Result::Ok(v) => v,
                    ::core::result::Result::Err(err) => return ::tinc::__private::handle_response_build_error(err),
                }
            };

            response.headers_mut().extend(metadata.into_headers());
            *response.extensions_mut() = extensions;
            response
        }
    };

    let axum_method = quote::format_ident!("{http_method}");

    Ok(GeneratedMethod {
        handler,
        route: quote!(.route(#full_path, ::tinc::reexports::axum::routing::#axum_method(#function_name::<T>))),
        path: full_path,
        openapi: openapiv3_1::PathItem::new(http_method, openapi),
    })
}

/// The parts of a service that the tonic client and server generation uses.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProcessedService {
    pub name: String,
    pub full_name: ProtoPath,
    pub package: ProtoPath,
    pub comments: Comments,
    pub methods: IndexMap<String, ProcessedServiceMethod>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ProcessedServiceMethod {
    pub codec_path: Option<ProtoPath>,
    pub input: ProtoServiceMethodIo,
    pub output: ProtoServiceMethodIo,
    pub comments: Comments,
}

pub(super) fn handle_service(
    service: &ProtoService,
    package: &mut Package,
    registry: &ProtoTypeRegistry,
) -> anyhow::Result<()> {
    let name = service
        .full_name
        .strip_prefix(&*service.package)
        .and_then(|s| s.strip_prefix('.'))
        .unwrap_or(&*service.full_name);

    let mut components = openapiv3_1::Components::new();
    let mut paths = openapiv3_1::Paths::builder();

    let snake_name = field_ident_from_str(name);
    let pascal_name = type_ident_from_str(name);

    let tinc_module_name = quote::format_ident!("{snake_name}_tinc");
    let server_module_name = quote::format_ident!("{snake_name}_server");
    let tinc_struct_name = quote::format_ident!("{pascal_name}Tinc");
    let package_name = format!("{}.{tinc_module_name}", service.package);
    let names = ServiceNames {
        name,
        package: &package_name,
        server_module: server_module_name.clone(),
        service_trait: pascal_name.clone(),
        tinc_struct: tinc_struct_name.clone(),
    };

    let mut method_tokens = Vec::new();
    let mut route_tokens = Vec::new();
    let mut method_codecs = Vec::new();
    let mut methods = IndexMap::new();

    for (method_name, method) in service.methods.iter() {
        for (idx, endpoint) in method.endpoints.iter().enumerate() {
            let function_name = quote::format_ident!("{method_name}_{idx}");
            let generated = generate_method(
                &names,
                &function_name,
                service,
                (method_name, method),
                endpoint,
                registry,
                &mut components,
            )?;
            method_tokens.push(generated.handler);
            route_tokens.push(generated.route);
            paths = paths.path(generated.path, generated.openapi);
        }

        let codec_path = if matches!(method.input.value_type(), ProtoValueType::Message(_)) {
            let input_path =
                registry.resolve_rust_path(&package_name, method.input.value_type().proto_path());
            let output_path =
                registry.resolve_rust_path(&package_name, method.output.value_type().proto_path());
            let codec_ident = format_ident!("{method_name}Codec");

            method_codecs.push(quote! {
                #[derive(Debug, Clone, Default)]
                #[doc(hidden)]
                pub struct #codec_ident<C>(C);

                #[allow(clippy::all, dead_code, unused_imports, unused_variables, unused_parens)]
                const _: () = {
                    #[derive(Debug, Clone, Default)]
                    pub struct Encoder<E>(E);
                    #[derive(Debug, Clone, Default)]
                    pub struct Decoder<D>(D);

                    impl<C> ::tinc::reexports::tonic::codec::Codec for #codec_ident<C>
                    where
                        C: ::tinc::reexports::tonic::codec::Codec<Encode = #output_path, Decode = #input_path>
                    {
                        type Encode = C::Encode;
                        type Decode = C::Decode;

                        type Encoder = C::Encoder;
                        type Decoder = Decoder<C::Decoder>;

                        fn encoder(&mut self) -> Self::Encoder {
                            ::tinc::reexports::tonic::codec::Codec::encoder(&mut self.0)
                        }

                        fn decoder(&mut self) -> Self::Decoder {
                            Decoder(
                                ::tinc::reexports::tonic::codec::Codec::decoder(&mut self.0)
                            )
                        }
                    }

                    impl<D> ::tinc::reexports::tonic::codec::Decoder for Decoder<D>
                    where
                        D: ::tinc::reexports::tonic::codec::Decoder<Item = #input_path, Error = ::tinc::reexports::tonic::Status>
                    {
                        type Item = D::Item;
                        type Error = ::tinc::reexports::tonic::Status;

                        fn decode(&mut self, buf: &mut ::tinc::reexports::tonic::codec::DecodeBuf<'_>) -> Result<Option<Self::Item>, Self::Error> {
                            match ::tinc::reexports::tonic::codec::Decoder::decode(&mut self.0, buf) {
                                ::core::result::Result::Ok(::core::option::Option::Some(item)) => {
                                    ::tinc::__private::TincValidate::validate_tonic(&item)?;
                                    ::core::result::Result::Ok(::core::option::Option::Some(item))
                                },
                                ::core::result::Result::Ok(::core::option::Option::None) => ::core::result::Result::Ok(::core::option::Option::None),
                                ::core::result::Result::Err(err) => ::core::result::Result::Err(err),
                            }
                        }

                        fn buffer_settings(&self) -> ::tinc::reexports::tonic::codec::BufferSettings {
                            ::tinc::reexports::tonic::codec::Decoder::buffer_settings(&self.0)
                        }
                    }
                };
            });

            Some(ProtoPath::new(format!("{package_name}.{codec_ident}")))
        } else {
            None
        };

        methods.insert(
            method_name.clone(),
            ProcessedServiceMethod {
                codec_path,
                input: method.input.clone(),
                output: method.output.clone(),
                comments: method.comments.clone(),
            },
        );
    }

    let openapi_tag = openapiv3_1::Tag::builder()
        .name(name)
        .description(service.comments.to_string())
        .build();
    let openapi = openapiv3_1::OpenApi::builder()
        .components(components)
        .paths(paths)
        .tags(vec![openapi_tag])
        .build();

    let json_openapi = openapi
        .to_json()
        .context("invalid openapi schema generation")?;

    package.push_item(parse_quote! {
        /// This module was automatically generated by `tinc`.
        #[allow(clippy::all)]
        pub mod #tinc_module_name {
            #![allow(
                unused_variables,
                dead_code,
                missing_docs,
                clippy::wildcard_imports,
                clippy::let_unit_value,
                unused_parens,
                irrefutable_let_patterns,
            )]

            /// A tinc service struct that exports gRPC routes via an axum router.
            pub struct #tinc_struct_name<T> {
                inner: ::std::sync::Arc<T>,
            }

            impl<T> #tinc_struct_name<T> {
                /// Create a new tinc service struct from a service implementation.
                pub fn new(inner: T) -> Self {
                    Self { inner: ::std::sync::Arc::new(inner) }
                }

                /// Create a new tinc service struct from an existing `Arc`.
                pub fn from_arc(inner: ::std::sync::Arc<T>) -> Self {
                    Self { inner }
                }
            }

            impl<T> ::std::clone::Clone for #tinc_struct_name<T> {
                fn clone(&self) -> Self {
                    Self { inner: ::std::clone::Clone::clone(&self.inner) }
                }
            }

            impl<T> ::std::fmt::Debug for #tinc_struct_name<T> {
                fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                    write!(f, stringify!(#tinc_struct_name))
                }
            }

            impl<T> ::tinc::TincService for #tinc_struct_name<T>
            where
                T: super::#server_module_name::#pascal_name
            {
                fn into_router(self) -> ::tinc::reexports::axum::Router {
                    #(#method_tokens)*

                    ::tinc::reexports::axum::Router::new()
                        #(#route_tokens)*
                        .with_state(self)
                }

                fn openapi_schema_str(&self) -> &'static str {
                    #json_openapi
                }
            }

            #(#method_codecs)*
        }
    });

    package.services.push(ProcessedService {
        name: name.to_owned(),
        full_name: service.full_name.clone(),
        package: service.package.clone(),
        comments: service.comments.clone(),
        methods,
    });

    Ok(())
}
