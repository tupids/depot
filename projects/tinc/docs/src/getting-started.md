# Getting started

Add the crates. Generated code uses `prost` and `tonic` directly, so your crate depends on
them too:

```toml
[dependencies]
tinc = "0.2"
prost = "0.14"
tonic = "0.14"
axum = "0.8"
tokio = { version = "1", features = ["full"] }

[build-dependencies]
tinc-build = "0.2"
```

Generate the code in `build.rs`. tinc-build adds `tinc/annotations.proto` to the include path
for you:

```rust,ignore
fn main() {
    tinc_build::Config::new()
        .compile_protos(&["proto/greeter.proto"], &["proto"])
        .unwrap();
}
```

Describe the service. Each `endpoint` adds a REST route that calls the gRPC method:

```protobuf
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
```

Include the generated module, implement the tonic service trait once, and serve it over both
protocols. `GreeterTinc` is the REST side and `TincService::into_router` turns it into an
axum router:

```rust,ignore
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
        .route(
            "/openapi.json",
            axum::routing::get(move || async move { openapi }),
        );

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
    axum::serve(listener, app).await.unwrap();
}
```

Now `curl -H 'content-type: application/json' -d '{"name": "troy"}' localhost:3000/hello`
and the gRPC call `greeter.Greeter/SayHello` reach the same `say_hello`.

For a service `Foo` in package `bar`, `tinc::include_proto!("bar")` gives you the prost
messages, `foo_server` and `foo_client` from tonic, and `foo_tinc::FooTinc` for REST. With no
argument, `tinc::include_proto!()` includes every package as nested modules.
