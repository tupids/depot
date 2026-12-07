# CEL in tinc

Validation rules in tinc are [CEL](https://github.com/google/cel-spec) expressions. tinc-build
compiles each one to Rust when your crate builds, so no CEL interpreter runs in your server. Parts
of an expression that only use constants are computed at build time, the rest become Rust code.

## Variables

- `input` is the value being checked: the field's value, a list item, a map key or value, or the
  whole message for a message-level rule.
- `this` is the value of the option a predefined rule is attached to. In
  `int32 age = 1 [(tinc.field).constraint.int32 = { gte: 18 }]`, the `gte` rule
  `input >= this` sees `this` as `18`.

Fields of messages are read with `.`, as in `input.address.city`. A oneof variant is read the same
way, `input.choice.name`, and reading a variant that is not set is an evaluation error. Lists and
maps are indexed with `[]`. Fields of the well-known types `Struct`, `Value` and `ListValue` are
read like JSON: `input.name`, `input[0]`.

## Values

| Type                    | From                                                                                                                           |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `int`, `uint`, `double` | Integer and float fields. Arithmetic between an `int` and a `uint` is done as `int`, and anything with a `double` as `double`. |
| `bool`                  | `bool` fields.                                                                                                                 |
| `string`, `bytes`       | `string` and `bytes` fields.                                                                                                   |
| `list`, `map`           | `repeated` and `map` fields, `ListValue` and `Struct`.                                                                         |
| `duration`, `timestamp` | `Duration` and `Timestamp` fields.                                                                                             |
| `enum`                  | Enum fields, see `enum()` below.                                                                                               |
| `null`                  | A missing optional value, or a failed conversion.                                                                              |

## Operators

| Operator             | Works on                                                                                                                    |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `+`                  | Numbers. Also joins strings, bytes, lists and maps.                                                                         |
| `-`, `*`, `/`, `%`   | Numbers. Integer overflow and division by zero are evaluation errors, and `%` does not take doubles.                        |
| `==`, `!=`           | Any values. Strings and bytes compare by content, a `duration` equals its number of seconds, and an enum equals its number. |
| `<`, `<=`, `>`, `>=` | Numbers, strings, bytes, durations and timestamps.                                                                          |
| `in`                 | `x in list` and `key in map`, and `"sub" in "string"` for substrings.                                                       |
| `&&`, `\|\|`, `!`    | Any values, by their truth (see `bool()`).                                                                                  |
| `cond ? a : b`       | Any values.                                                                                                                 |

## Functions

| Function                               | Called on                | Returns                                                                                                                                                                        |
| -------------------------------------- | ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `size()`                               | string, bytes, list, map | The length as `uint`. The length of a string is in bytes.                                                                                                                      |
| `contains(x)`                          | string, bytes, list, map | Whether the value contains `x`: a substring, an item or a key.                                                                                                                 |
| `startsWith(x)`, `endsWith(x)`         | string, bytes            | Whether the value starts or ends with `x`.                                                                                                                                     |
| `matches(regex)`                       | string, bytes            | Whether the value matches the regular expression. The regex must be a constant string, and is compiled once. Bytes that are not UTF-8 never match.                             |
| `isEmail()`, `isHostname()`, `isUri()` | string, bytes            | Whether the value is an email address, a host name or an absolute URI.                                                                                                         |
| `isIpv4()`, `isIpv6()`                 | string, bytes            | Whether the value is an address in text form, or 4 or 16 raw bytes.                                                                                                            |
| `isUuid()`, `isUlid()`                 | string, bytes            | Whether the value is a UUID or ULID in text form, or 16 raw bytes.                                                                                                             |
| `isNaN()`, `isInf()`                   | numbers                  | Whether the value is NaN or infinite. Integers never are.                                                                                                                      |
| `all(x, expr)`                         | list, map                | Whether `expr` is true for every item, or every key of a map.                                                                                                                  |
| `exists(x, expr)`                      | list, map                | Whether `expr` is true for at least one item.                                                                                                                                  |
| `existsOne(x, expr)`                   | list, map                | Whether `expr` is true for exactly one item.                                                                                                                                   |
| `filter(x, expr)`                      | list, map                | A list of the items for which `expr` is true.                                                                                                                                  |
| `map(x, expr)`                         | list, map                | A list of `expr` for each item.                                                                                                                                                |
| `string()`                             | any                      | The value as a string. Bytes that are not UTF-8 are replaced, and enums give their name.                                                                                       |
| `bytes()`                              | string, bytes            | The value as bytes.                                                                                                                                                            |
| `int()`, `uint()`, `double()`          | string, numbers          | The value as that number type, or `null` when a string does not parse or a number does not fit.                                                                                |
| `bool()`                               | any                      | The truth of the value. Empty strings, bytes, lists and maps, zero, `null` and unknown enum values are false.                                                                  |
| `enum()`, `enum(path)`                 | int, enum                | The number as a value of an enum type. Without `path` it uses the type of the field. `path` is the full proto name of the enum, such as `'pkg.Color'`, and must be a constant. |
| `has(field)`                           | none                     | Whether the field path exists on the type. It is decided at build time.                                                                                                        |
| `dyn(expr)`                            | none                     | `expr`, computed at runtime instead of at build time.                                                                                                                          |

## Messages

The `message` of a rule may contain `{expr}` parts, which are CEL expressions converted to strings,
as in `"must be at least {this} long, got {input.size()}"`.

## Errors

A rule that is false reports its message for the field. An expression that cannot be evaluated, for
example an index past the end of a list or a `uint` subtraction below zero, fails the request with
an internal error instead.
