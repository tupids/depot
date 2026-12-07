# Validation

`(tinc.field).constraint` adds rules for each field type: lengths and patterns for strings,
bounds for numbers, sizes for lists and maps, and rules for map keys, map values and list
items. The full list is in [`annotations.proto`](annotations.md):

```protobuf
message TestRequest {
    string name = 1 [(tinc.field).constraint.string = { min_len: 1, max_len: 10 }];
    map<string, int32> things = 2 [(tinc.field).constraint.map = {
        key: { string: { min_len: 1, max_len: 10 } }
        value: { int32: { gte: 0, lte: 100 } }
    }];
}
```

Your own rules are [CEL](cel.md) expressions. On a field `input` is the field's value, and on a
message `input` is the whole message, so a rule can compare fields. `{...}` in the message is
itself an expression:

```protobuf
message PasswordChange {
    option (tinc.message).cel = {
        expression: "input.new_password != input.old_password"
        message: "the new password must differ from the old one"
    };

    string old_password = 1;
    string new_password = 2 [(tinc.field).constraint.cel = {
        expression: "input.size() >= 8"
        message: "must be at least 8 bytes, got {input.size()}"
    }];
}
```

A rule you use on many fields can become your own field option. In its expression `this` is
the value the option is set to:

```protobuf
extend google.protobuf.FieldOptions {
    string must_eq = 10200 [(tinc.predefined).cel = {
        expression: "input == this"
        message: "must equal `{this}` but got `{input}`"
    }];
}

message TestRequest {
    string name = 1 [(must_eq) = "troy"];
}
```

Rules run on every request, after the JSON is read for REST and while the message is decoded
for gRPC. Tinc reports every problem at once instead of stopping at the first. [Errors](errors.md)
shows what clients get back.
