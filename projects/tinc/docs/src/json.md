# JSON shape

Fields use their proto names unless renamed. These annotations change the JSON form:

- `(tinc.message).rename_all` and `(tinc.field).rename` rename fields, for example
  `rename_all: CAMEL_CASE`.
- `(tinc.field).flatten` moves the fields of a message or oneof up into the parent object.
- `(tinc.field).visibility` can be `INPUT_ONLY`, `OUTPUT_ONLY` or `SKIP`, to hide a field when
  writing, when reading, or both. Enum variants take the same option.
- `(tinc.field).json_omittable` decides what happens to a missing field, see below.

Fields without `optional` are required in JSON. A request that leaves one out gets a
`missing field` error, so clients cannot send a default value by accident. Mark the field
`json_omittable: TRUE` to use the default instead, and to leave default values out of
responses. `TRUE_BUT_STILL_SERIALIZE` accepts a missing field but always writes it.
`optional` fields may be missing or `null`.

Enums are written by name, with the enum's prefix removed: `COLOR_RED` in `enum Color` is
`"RED"`. `(tinc.enum).rename_all` and `(tinc.variant).rename` change the names, and
`(tinc.enum).repr_enum` writes numbers instead.

A oneof is an object with one key, the variant's name: `{"pick": {"label": "x"}}`. With
`(tinc.oneof).tagged = { tag: "kind", content: "value" }` it is written as
`{"pick": {"kind": "label", "value": "x"}}`, and `(tinc.oneof).flatten` puts the variant's key
in the parent object.

The well-known types use the proto3 JSON forms: a `Timestamp` is an RFC 3339 string, a
`Duration` is a string such as `"1.5s"`, and `Struct`, `Value` and `ListValue` are plain JSON.
Wrapper types such as `google.protobuf.StringValue` are plain values. `bytes` are base64, and
reading accepts both the standard and the URL-safe alphabet, with or without padding.

Floats reject `NaN` and the infinities unless the field is listed with
`Config::float_with_non_finite_vals` in tinc-build. Such fields read and write them as the
strings `"NaN"`, `"Infinity"` and `"-Infinity"`.
