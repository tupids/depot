# tinc

tinc serves one protobuf service as both a gRPC API and a JSON REST API, with the same validation
on both and an OpenAPI 3.1 document for the REST side.

You describe the REST endpoints, the JSON shape and the validation rules with annotations in your
`.proto` files. tinc-build generates the prost messages, the tonic client and server, and an axum
router that calls the same service implementation. Validation rules are [CEL](cel.md) expressions
that are compiled to Rust at build time, so no interpreter runs in your server.

Start with [Getting started](getting-started.md).
