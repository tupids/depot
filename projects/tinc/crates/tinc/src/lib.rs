//! Tinc serves one protobuf service as both a gRPC API and a JSON REST API, with the same
//! validation on both and an OpenAPI 3.1 document for the REST side.
//!
//! You describe the REST endpoints, the JSON shape and the validation rules with annotations in
//! your `.proto` files. [tinc-build](https://docs.rs/tinc-build) generates the prost messages,
//! the tonic client and server, and an axum router that calls the same service implementation.
//! Validation rules are CEL expressions that are compiled to Rust at build time, so no
//! interpreter runs in your server.
#![cfg_attr(
    feature = "docs",
    doc = "\n\nSee the [changelog][changelog] for a full release history."
)]
#![cfg_attr(feature = "docs", doc = "## Feature flags")]
#![cfg_attr(feature = "docs", doc = document_features::document_features!())]
//! ## Getting started
//!
//! Add the crates. Generated code uses `prost` and `tonic` directly, so your crate depends on
//! them too:
//!
//! ```toml
//! [dependencies]
//! tinc = "0.2"
//! prost = "0.14"
//! tonic = "0.14"
//! axum = "0.8"
//! tokio = { version = "1", features = ["full"] }
//!
//! [build-dependencies]
//! tinc-build = "0.2"
//! ```
//!
//! Generate the code in `build.rs`. tinc-build adds `tinc/annotations.proto` to the include path
//! for you:
//!
//! ```rust,ignore
//! fn main() {
//!     tinc_build::Config::new()
//!         .compile_protos(&["proto/greeter.proto"], &["proto"])
//!         .unwrap();
//! }
//! ```
//!
//! Describe the service. Each `endpoint` adds a REST route that calls the gRPC method:
//!
//! ```protobuf
//! syntax = "proto3";
//!
//! package greeter;
//!
//! import "tinc/annotations.proto";
//!
//! service Greeter {
//!     rpc SayHello(HelloRequest) returns (HelloResponse) {
//!         option (tinc.method).endpoint = { post: "/hello" };
//!         option (tinc.method).endpoint = { get: "/hello/{name}" };
//!     }
//! }
//!
//! message HelloRequest {
//!     string name = 1 [(tinc.field).constraint.string = { min_len: 1, max_len: 32 }];
//! }
//!
//! message HelloResponse {
//!     string message = 1;
//! }
//! ```
//!
//! Include the generated module, implement the tonic service trait once, and serve it over both
//! protocols. `GreeterTinc` is the REST side and [`TincService::into_router`] turns it into an
//! axum router:
//!
//! ```rust,ignore
//! use std::sync::Arc;
//!
//! use tinc::TincService;
//!
//! mod pb {
//!     tinc::include_proto!("greeter");
//! }
//!
//! struct Greeter;
//!
//! #[tonic::async_trait]
//! impl pb::greeter_server::Greeter for Greeter {
//!     async fn say_hello(
//!         &self,
//!         request: tonic::Request<pb::HelloRequest>,
//!     ) -> tonic::Result<tonic::Response<pb::HelloResponse>> {
//!         let message = format!("hello {}", request.get_ref().name);
//!         Ok(tonic::Response::new(pb::HelloResponse { message }))
//!     }
//! }
//!
//! #[tokio::main]
//! async fn main() {
//!     let greeter = Arc::new(Greeter);
//!     let rest = pb::greeter_tinc::GreeterTinc::from_arc(greeter.clone());
//!     let openapi = rest.openapi_schema_str();
//!     let grpc = pb::greeter_server::GreeterServer::from_arc(greeter);
//!
//!     let app = rest
//!         .into_router()
//!         .merge(tonic::service::Routes::new(grpc).into_axum_router())
//!         .route("/openapi.json", axum::routing::get(move || async move { openapi }));
//!
//!     let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
//!     axum::serve(listener, app).await.unwrap();
//! }
//! ```
//!
//! Now `curl -H 'content-type: application/json' -d '{"name": "troy"}' localhost:3000/hello`
//! and the gRPC call `greeter.Greeter/SayHello` reach the same `say_hello`.
//!
//! For a service `Foo` in package `bar`, `tinc::include_proto!("bar")` gives you the prost
//! messages, `foo_server` and `foo_client` from tonic, and `foo_tinc::FooTinc` for REST. With no
//! argument, `tinc::include_proto!()` includes every package as nested modules.
//!
//! ## Guide
//!
//! The `docs/` folder of the repository holds the full guide as an mdBook:
//!
//! - Endpoints: path parameters, query strings, request and response bodies.
//! - JSON shape: renaming, flattening, required fields, enums, oneofs and well-known types.
//! - Validation: built-in constraints and your own CEL rules, and the errors clients get.
//! - CEL: the functions and operators rules can use.
//! - Errors: real responses for bad requests, failed rules and errors from your service.
//! - OpenAPI, and the design choices behind tinc.
//!
//! The options themselves are listed in [`annotations.proto`](Annotations).
//!
//! ## License
//!
//! This project is licensed under the MIT or Apache-2.0 license.
//! You can choose between one of them if you use this work.
//!
//! `SPDX-License-Identifier: MIT OR Apache-2.0`
#![cfg_attr(docsrs, feature(doc_cfg))]
#![deny(missing_docs)]
#![deny(unreachable_pub)]
// TODO: Can't enable this because of the path attribute on private below.
// #![deny(clippy::mod_module_files)]
#![deny(clippy::undocumented_unsafe_blocks)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

#[doc(hidden)]
pub mod reexports {
    pub use {
        axum, bytes, chrono, http, mediatype, prost, prost_types, regex, serde, serde_derive,
        serde_json, serde_repr, tonic, tonic_prost,
    };
}

#[doc(hidden)]
#[path = "private/mod.rs"]
pub mod __private;

pub mod well_known;

pub use openapiv3_1 as openapi;

/// TincServices are typically generated by the `tinc-build`
/// crate and this trait lets you convert the service
/// into an axum router.
pub trait TincService {
    /// Convert the service into an axum router.
    fn into_router(self) -> axum::Router;

    /// Get the raw openapi spec for this tinc service.
    fn openapi_schema_str(&self) -> &'static str;

    /// Get the openapi spec for this service.
    fn openapi_schema(&self) -> openapiv3_1::OpenApi {
        serde_json::from_str(self.openapi_schema_str()).expect("invalid openapi schema")
    }
}

/// Include the proto by specifying the package.
#[macro_export]
macro_rules! include_proto {
    ($package:tt) => {
        include!(concat!(env!("OUT_DIR"), concat!("/", $package, ".rs")));
    };
    () => {
        include!(concat!(env!("OUT_DIR"), concat!("/___root_module.rs")));
    };
}

/// Changelogs generated by [embed-changelog]
#[cfg(feature = "docs")]
#[embed_changelog::changelog]
pub mod changelog {}

/// [`annotations.proto`](https://github.com/ScuffleCloud/scuffle/blob/main/crates/tinc/annotations.proto)
#[cfg(feature = "docs")]
#[doc = concat!("```protobuf\n", include_str!("../annotations.proto") ,"```")]
pub type Annotations = ();
