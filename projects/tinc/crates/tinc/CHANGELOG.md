# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- prost is the only code generator: `tinc_build::Config::new()` replaces `Config::prost()` and `Mode`, and the `prost` and `tonic` features of `tinc` are gone.
- `tinc-pb-prost` is merged into `tinc-build`.
- Generated enums no longer register themselves with `linkme`.
- Validation errors in map values name the key as `field["key"]`, as deserialization errors already did.
- The gRPC code `AlreadyExists` maps to HTTP 409 instead of 208.
- The path argument of the CEL `enum()` function must be a constant string, such as `input.enum('pkg.Kind')`.
- CEL can read fields of the well-known types: timestamps, durations, structs, values and lists, including member access, indexing and comprehensions over them. Durations and timestamps can be compared.
- Updated base64, mediatype, serde_qs, syn, prettyplease, convert_case and ulid to their latest major versions, and dropped `fmtools` for `std::fmt::from_fn`.

### Fixed

- migrate doc_auto_cfg -> doc_cfg
- _(tinc)_ message cel expressions
- Runtime CEL arithmetic swapped its operands, so `a - b` computed `b - a`.
- `fixed32`, `fixed64`, `sfixed32` and `sfixed64` fields were treated as floats in CEL and OpenAPI.
- CEL expressions that index a repeated field, read an attribute of a dynamic value, or use a constant map or enum next to runtime values generated code that did not compile.
- Path parameters of type `Duration`, `Timestamp` or `Value` generated code that did not compile.
- `Duration` values with negative nanoseconds serialized wrongly, and `Timestamp` values after 2262 overflowed.
- `{` and `}` in constant parts of an error message broke the generated `format!`.
- `"".contains("")` and `"" in x` in CEL panicked.
- Reading a oneof variant in CEL, such as `input.choice.name`, generated code that did not compile.
- Some CEL errors named the wrong operation, such as `startsWith` for `endsWith`.
- Enum schemas with input or output only variants were added to the OpenAPI document again for every use.

## [0.2.0](https://github.com/ScuffleCloud/scuffle/releases/tag/tinc-v0.2.0) - 2025-08-06

[View diff on diff.rs](https://diff.rs/tinc/0.1.7/tinc/0.2.0/Cargo.toml)

- chore: bump tonic & prost versions to 0.14 ([#511](https://github.com/scufflecloud/scuffle/pull/511)) (@TroyKomodo)

## [0.1.7](https://github.com/ScuffleCloud/scuffle/releases/tag/tinc-v0.1.7) - 2025-07-12

[View diff on diff.rs](https://diff.rs/tinc/0.1.6/tinc/0.1.7/Cargo.toml)

- chore: fix clippy::manual_is_multiple_of ([#504](https://github.com/scufflecloud/scuffle/pull/504)) (@lennartkloock)

## [0.1.6](https://github.com/ScuffleCloud/scuffle/releases/tag/tinc-v0.1.6) - 2025-06-16

[View diff on diff.rs](https://diff.rs/tinc/0.1.5/tinc/0.1.6/Cargo.toml)

- chore: update fmt style ([#496](https://github.com/scufflecloud/scuffle/pull/496)) (@troykomodo)

## [0.1.5](https://github.com/ScuffleCloud/scuffle/releases/tag/tinc-v0.1.5) - 2025-06-11

[View diff on diff.rs](https://diff.rs/tinc/0.1.4/tinc/0.1.5/Cargo.toml)

- chore: bump mediatype to `0.20` ([#491](https://github.com/scufflecloud/scuffle/pull/491)) (@troykomodo)

## [0.1.4](https://github.com/ScuffleCloud/scuffle/releases/tag/tinc-v0.1.4) - 2025-06-09

[View diff on diff.rs](https://diff.rs/tinc/0.1.3/tinc/0.1.4/Cargo.toml)

- feat: allow generating root module which will include all protos ([#455](https://github.com/scufflecloud/scuffle/pull/455)) (@troykomodo)
- fix: fix codegen for non-message service inputs ([#455](https://github.com/scufflecloud/scuffle/pull/455)) (@troykomodo)

## [0.1.3](https://github.com/ScuffleCloud/scuffle/releases/tag/tinc-v0.1.3) - 2025-05-30

[View diff on diff.rs](https://diff.rs/tinc/0.1.2/tinc/0.1.3/Cargo.toml)

- chore: cleaned up grouped dependencies ([#473](https://github.com/scufflecloud/scuffle/pull/473)) (@troykomodo)

## [0.1.2](https://github.com/ScuffleCloud/scuffle/releases/tag/tinc-v0.1.2) - 2025-05-17

[View diff on diff.rs](https://diff.rs/tinc/0.1.1/tinc/0.1.2/Cargo.toml)

- chore: fix changelog entry & release process ([#465](https://github.com/scufflecloud/scuffle/pull/465)) (@troykomodo, @SimaoMoreira5228, @philipch07)

## [0.1.1](https://github.com/ScuffleCloud/scuffle/releases/tag/tinc-v0.1.1) - 2025-05-14

[View diff on diff.rs](https://diff.rs/tinc/0.1.0/tinc/0.1.1/Cargo.toml)

- chore: cleanup readme and crate docs ([#458](https://github.com/scufflecloud/scuffle/pull/458)) (@troykomodo)
- feat: initial implementation ([#405](https://github.com/scufflecloud/scuffle/pull/405)) (@troykomodo)
