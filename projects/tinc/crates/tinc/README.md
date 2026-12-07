<!-- dprint-ignore-file -->
<!-- sync-readme title [[ -->
# tinc
<!-- sync-readme ]] -->

> [!WARNING]  
> This crate is under active development and may not be stable.

<!-- sync-readme badge [[ -->
[![docs.rs](https://img.shields.io/docsrs/tinc/0.2.3.svg?logo=docs.rs&label=docs.rs&style=flat-square)](https://docs.rs/tinc/0.2.3)
[![crates.io](https://img.shields.io/badge/crates.io-v0.2.3-orange?style=flat-square&logo=rust&logoColor=white)](https://crates.io/crates/tinc/0.2.3)
![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-purple.svg?style=flat-square)
![Crates.io Size](https://img.shields.io/crates/size/tinc/0.2.3.svg?style=flat-square)
![Crates.io Downloads](https://img.shields.io/crates/dv/tinc/0.2.3.svg?&label=downloads&style=flat-square)
<!-- sync-readme ]] -->

---

<!-- sync-readme rustdoc [[ -->
Tinc serves one protobuf service as both a gRPC API and a JSON REST API, with the same
validation on both and an OpenAPI 3.1 document for the REST side.

You describe the REST endpoints, the JSON shape and the validation rules with annotations in
your `.proto` files. [tinc-build](https://docs.rs/tinc-build) generates the prost messages,
the tonic client and server, and an axum router that calls the same service implementation.
Validation rules are CEL expressions that are compiled to Rust at build time, so no
interpreter runs in your server.

See the [changelog](./CHANGELOG.md) for a full release history.

### Feature flags

* **`docs`** —  Enables changelog and documentation of feature flags

### Getting started

Add the crates. Generated code uses `prost` and `tonic` directly, so your crate depends on
them too:

````toml
[dependencies]
tinc = "0.2"
prost = "0.14"
tonic = "0.14"
axum = "0.8"
tokio = { version = "1", features = ["full"] }

[build-dependencies]
tinc-build = "0.2"
````

Generate the code in `build.rs`. tinc-build adds `tinc/annotations.proto` to the include path
for you:

````rust,ignore
fn main() {
    tinc_build::Config::new()
        .compile_protos(&["proto/greeter.proto"], &["proto"])
        .unwrap();
}
````

Describe the service. Each `endpoint` adds a REST route that calls the gRPC method:

````protobuf
syntax = "proto3";

package greeter;

import "tinc/annotations.proto";

service Greeter {
    rpc SayHello(HelloRequest) returns (HelloResponse) {
        option (tinc.method).endpoint = { post: "/hello" };
        option (tinc.method).endpoint = { get: "/hello/{name}" };
    }
}

message HelloRequest {
    string name = 1 [(tinc.field).constraint.string = { min_len: 1, max_len: 32 }];
}

message HelloResponse {
    string message = 1;
}
````

Include the generated module, implement the tonic service trait once, and serve it over both
protocols. `GreeterTinc` is the REST side and [`TincService::into_router`](https://docs.rs/tinc/0.2.3/tinc/TincService/fn.into_router.html) turns it into an
axum router:

````rust,ignore
use std::sync::Arc;

use tinc::TincService;

mod pb {
    tinc::include_proto!("greeter");
}

struct Greeter;

#[tonic::async_trait]
impl pb::greeter_server::Greeter for Greeter {
    async fn say_hello(
        &self,
        request: tonic::Request<pb::HelloRequest>,
    ) -> tonic::Result<tonic::Response<pb::HelloResponse>> {
        let message = format!("hello {}", request.get_ref().name);
        Ok(tonic::Response::new(pb::HelloResponse { message }))
    }
}

#[tokio::main]
async fn main() {
    let greeter = Arc::new(Greeter);
    let rest = pb::greeter_tinc::GreeterTinc::from_arc(greeter.clone());
    let openapi = rest.openapi_schema_str();
    let grpc = pb::greeter_server::GreeterServer::from_arc(greeter);

    let app = rest
        .into_router()
        .merge(tonic::service::Routes::new(grpc).into_axum_router())
        .route("/openapi.json", axum::routing::get(move || async move { openapi }));

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
````

Now `curl -H 'content-type: application/json' -d '{"name": "troy"}' localhost:3000/hello`
and the gRPC call `greeter.Greeter/SayHello` reach the same `say_hello`.

For a service `Foo` in package `bar`, `tinc::include_proto!("bar")` gives you the prost
messages, `foo_server` and `foo_client` from tonic, and `foo_tinc::FooTinc` for REST. With no
argument, `tinc::include_proto!()` includes every package as nested modules.

### Guide

The `docs/` folder of the repository holds the full guide as an mdBook:

* Endpoints: path parameters, query strings, request and response bodies.
* JSON shape: renaming, flattening, required fields, enums, oneofs and well-known types.
* Validation: built-in constraints and your own CEL rules, and the errors clients get.
* CEL: the functions and operators rules can use.
* Errors: real responses for bad requests, failed rules and errors from your service.
* OpenAPI, and the design choices behind tinc.

The options themselves are listed in [`annotations.proto`](./annotations.proto).

### License

This project is licensed under the MIT or Apache-2.0 license.
You can choose between one of them if you use this work.

`SPDX-License-Identifier: MIT OR Apache-2.0`
<!-- sync-readme ]] -->
