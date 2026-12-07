# Endpoints

An endpoint names an HTTP method and a path. Path parameters fill fields of the request, and a
dotted name such as `{user.id}` fills a nested field. A service can put a prefix in front of
all its paths:

```protobuf
service Users {
    option (tinc.service).prefix = "/v1";

    rpc UpdateUser(UpdateUserRequest) returns (User) {
        option (tinc.method).endpoint = {
            patch: "/users/{user.id}"
            request: { json: { field: "user" } }
        };
    }
}
```

The rest of the request comes from one place, set with `request`:

| Mode     | Default for            | Reads                                                                                                          |
| -------- | ---------------------- | -------------------------------------------------------------------------------------------------------------- |
| `query`  | `GET`, `DELETE`        | The query string, as nested `deepObject` parameters.                                                           |
| `json`   | `POST`, `PUT`, `PATCH` | A JSON body. The request must send `content-type: application/json`, a body without a content type is ignored. |
| `text`   |                        | The raw body into a `string` field.                                                                            |
| `binary` |                        | The raw body into a `bytes` field. `content_type_field` stores the request's content type in a string field.   |

Each mode takes a `field` to read into a sub-message or field instead of the whole request,
which is how a path parameter and a body fill different parts of the same message.

The response is the whole message as JSON by default. `response` returns one field instead,
as `json`, as `text` from a string field, or as `binary` from a bytes field, with
`content_type_field` naming a field that holds the response's content type.
