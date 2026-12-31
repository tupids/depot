# Design choices

1. Use a custom proto definition for the proto schema instead of using [google predefined ones](https://github.com/googleapis/googleapis/blob/master/google/api/http.proto).

The reasoning is because we wanted to support additional features that google did not have, we can add a compatibility layer to convert from google to our version if we want in the future. Such as CEL based validation, openapi schema, json flatten / tagged oneofs.

2. Non-proto3-optional fields are required for JSON.

If a field is not marked as ``optional`` then it is required by default and not providing it will result in an error returned during deserialization. You can opt-out of this behaviour using ``[(tinc.field).json_omittable = TRUE]`` which will make it so if the value is not provided it will use the default value (same behaviour as protobuf)`. The rationale behind this is from the way REST apis are typically used. Normally you provide all the fields you want and you do not have default values for rest APIs. So allowing fields to be defaulted may cause some issues related to people not providing required fields but the default value is a valid value for that field and then the endpoint misbehaves.

3. Stop on last error.

Typically when using serde we stop on the first error. We believe that makes errors less valuable since we only ever get the first error that occurred in the stream instead of every error we had. There are some libraries that aim to solve this issue such as [`eserde`](https://lib.rs/crates/eserde) however we opted to build our solution fully custom since their's have quite a few drawbacks and we (at compile time) know the full structure since its defined in the protobuf schema, allowing us to generate better code for the deserialization process and store errors more effectively without introducing much/any runtime overhead.

## What is not supported yet

- REST streaming. A streaming method works over gRPC but cannot have REST endpoints.
- Multipart forms.

## Alternatives

### GRPc-Gateway

[GRPc-Gateway](https://grpc-ecosystem.github.io/grpc-gateway/) is the most popular way of converting from GRPc endpoint to rest endpoints using google's protoschema for doing so. The reason I dont like grpc-gateway stems from 2 things:

1. grpc gateway requires a reverse proxy or external service which does the transcoding and then forwards you http requests.
2. You do not have any control over how the json is structured. It uses protobuf-json schema encoding.

### GRPc-Web

[GRPc-Web](https://github.com/grpc/grpc-web) is a browser compatible version of the grpc spec. This is good for maintaining a single api across browsers / servers, but if you still want a rest API for your service it does not help with that.
