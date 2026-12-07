# Errors

Every example on this page is a real response, from the accounts service in
`crates/tinc-integration-tests/pb/errors.proto`. The tests in
`crates/tinc-integration-tests/src/errors.rs` check them, so they stay current.

```protobuf
message CreateAccountRequest {
    option (tinc.message).cel = {
        message: "a username cannot be its own email"
        expression: "input.username != input.email"
    };

    string username = 1 [(tinc.field).constraint.string = { min_len: 3, max_len: 20 }];
    string email = 2 [(tinc.field).constraint.string = { email: true }];
    uint32 age = 3 [(tinc.field).constraint.uint32 = { gte: 18 }];
    Address address = 4;
    repeated string tags = 5 [(tinc.field).constraint.repeated = {
        max_len: 3
        item: { string: { min_len: 1 } }
    }];
    map<string, int32> limits = 6 [(tinc.field).constraint.map = {
        value: { int32: { gte: 0 } }
    }];
}

message Address {
    string city = 1 [(tinc.field).constraint.string = { min_len: 1 }];
    string country = 2 [(tinc.field).constraint.string = { len: 2 }];
}
```

`POST /accounts` creates an account and `GET /accounts/{id}` reads one, where `id` must be a UUID.

## The shape of an error

Every REST error has the same JSON body. `code` repeats the HTTP status, `message` says what went
wrong, and `details` is there when there is more to say. For a bad request, `details.request.violations`
lists every problem with the field it is about.

## Bad JSON

All problems in a body are reported together: a value of the wrong type, a field the message does
not have, and a required field that is missing.

```json
{
    "username": 42,
    "email": "troy@example.com",
    "nickname": "t",
    "address": { "city": "Oslo", "country": "NO" },
    "tags": [],
    "limits": {}
}
```

```text
400 Bad Request
```

```json
{
  "code": "400",
  "details": {
    "request": {
      "violations": [
        {
          "description": "invalid type: integer `42`, expected a string at line 2 column 23",
          "field": "username"
        },
        {
          "description": "unknown field",
          "field": "nickname"
        },
        {
          "description": "value must be at least `3` characters long",
          "field": "username"
        },
        {
          "description": "missing field",
          "field": "age"
        }
      ]
    }
  },
  "message": "bad request"
}
```

A field that fails to parse keeps its default value, and the rules still check that value. That is
why `username` has a second violation here.

## Failed rules

The field of each violation is a path into the request: `address.city` for a nested message,
`tags[1]` for a list item and `limits["daily"]` for a map value.

```json
{
    "username": "ab",
    "email": "not-an-email",
    "age": 16,
    "address": { "city": "", "country": "NOR" },
    "tags": ["new", ""],
    "limits": { "daily": -5 }
}
```

```text
400 Bad Request
```

```json
{
  "code": "400",
  "details": {
    "request": {
      "violations": [
        {
          "description": "value must be at least `3` characters long",
          "field": "username"
        },
        {
          "description": "value must be a valid email address",
          "field": "email"
        },
        {
          "description": "value must be greater than or equal to `18`",
          "field": "age"
        },
        {
          "description": "value must be at least `1` characters long",
          "field": "address.city"
        },
        {
          "description": "value must be exactly `2` characters long",
          "field": "address.country"
        },
        {
          "description": "value must be at least `1` characters long",
          "field": "tags[1]"
        },
        {
          "description": "value must be greater than or equal to `0`",
          "field": "limits[\"daily\"]"
        }
      ]
    }
  },
  "message": "bad request"
}
```

A rule on the whole message has no field. Sending `troy@example.com` as both the username and the
email gives:

```json
{
  "code": "400",
  "details": {
    "request": {
      "violations": [
        {
          "description": "a username cannot be its own email"
        }
      ]
    }
  },
  "message": "bad request"
}
```

Path parameters are checked by the same rules. `GET /accounts/123` gives:

```json
{
  "code": "400",
  "details": {
    "request": {
      "violations": [
        {
          "description": "value must be a valid uuid",
          "field": "id"
        }
      ]
    }
  },
  "message": "bad request"
}
```

## Unreadable requests

When the body cannot be read at all, the error has only a message. A body cut short:

```json
{
  "code": "400",
  "message": "failed to deserialize body: EOF while parsing a value at line 1 column 22"
}
```

A JSON endpoint called with `content-type: text/plain`:

```json
{
  "code": "400",
  "message": "content-type header is not application/json"
}
```

## Errors from your service

A `tonic::Status` returned by your handler becomes a REST error. The gRPC code picks the HTTP
status, and details added with `tonic_types::StatusExt` appear under `details`:

```rust,ignore
use tonic_types::{ErrorDetails, StatusExt};

let mut details = ErrorDetails::new();
details.set_resource_info("account", &id, "", "no account has this id");
details.add_help_link("list accounts", "https://example.com/docs/accounts");
return Err(tonic::Status::with_error_details(tonic::Code::NotFound, "account not found", details));
```

```text
404 Not Found
```

```json
{
  "code": "404",
  "details": {
    "help": [
      {
        "description": "list accounts",
        "url": "https://example.com/docs/accounts"
      }
    ],
    "resource": {
      "description": "no account has this id",
      "name": "00000000-0000-4000-8000-000000000000",
      "type": "account"
    }
  },
  "message": "account not found"
}
```

A field violation added with `add_bad_request_violation` looks like tinc's own. Returning
`ALREADY_EXISTS` for a username that is taken:

```text
409 Conflict
```

```json
{
  "code": "409",
  "details": {
    "request": {
      "violations": [
        {
          "description": "this username is already in use",
          "field": "username"
        }
      ]
    }
  },
  "message": "account exists"
}
```

The gRPC codes map to these statuses:

| gRPC code                          | HTTP status |
| ---------------------------------- | ----------- |
| `OK`                               | 200         |
| `INVALID_ARGUMENT`, `OUT_OF_RANGE` | 400         |
| `UNAUTHENTICATED`                  | 401         |
| `PERMISSION_DENIED`                | 403         |
| `NOT_FOUND`                        | 404         |
| `ALREADY_EXISTS`                   | 409         |
| `FAILED_PRECONDITION`              | 412         |
| `RESOURCE_EXHAUSTED`               | 429         |
| `CANCELLED`, `ABORTED`             | 499         |
| `UNKNOWN`, `INTERNAL`, `DATA_LOSS` | 500         |
| `UNIMPLEMENTED`                    | 501         |
| `UNAVAILABLE`                      | 503         |
| `DEADLINE_EXCEEDED`                | 504         |

`details` can also hold `retry`, `debug`, `quota`, `error`, `precondition` and `localized`, one for
each kind of `google.rpc` error detail.

## gRPC clients

A gRPC client gets the same rules as an `INVALID_ARGUMENT` status with a `google.rpc.BadRequest`
detail. The field paths use proto names. A request with the same `username`, `email`, `age` and
`limits` as above, sent over gRPC:

```text
InvalidArgument bad request
username: value must be at least `3` characters long
email: value must be a valid email address
age: value must be greater than or equal to `18`
limits["daily"]: value must be greater than or equal to `0`
```

## Expressions that fail

A rule that cannot be evaluated, such as an index past the end of a list or reading a oneof
variant that is not set, does not mean the request is wrong. It fails the request with `500` over
REST and `INTERNAL` over gRPC, with the expression and field in the message.
