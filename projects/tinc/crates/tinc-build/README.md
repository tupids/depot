<!-- dprint-ignore-file -->
<!-- sync-readme title [[ -->
# tinc-build
<!-- sync-readme ]] -->

> [!WARNING]  
> This crate is under active development and may not be stable.

<!-- sync-readme badge [[ -->
[![docs.rs](https://img.shields.io/docsrs/tinc-build/0.2.3.svg?logo=docs.rs&label=docs.rs&style=flat-square)](https://docs.rs/tinc-build/0.2.3)
[![crates.io](https://img.shields.io/badge/crates.io-v0.2.3-orange?style=flat-square&logo=rust&logoColor=white)](https://crates.io/crates/tinc-build/0.2.3)
![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-purple.svg?style=flat-square)
![Crates.io Size](https://img.shields.io/crates/size/tinc-build/0.2.3.svg?style=flat-square)
![Crates.io Downloads](https://img.shields.io/crates/dv/tinc-build/0.2.3.svg?&label=downloads&style=flat-square)
<!-- sync-readme ]] -->

---

<!-- sync-readme rustdoc [[ -->
The code generator for [`tinc`](https://crates.io/crates/tinc).

### Feature flags

* **`docs`** —  Enables documentation of feature flags

### Usage

In your `build.rs`:

````rust,no_run
fn main() {
    tinc_build::Config::new()
        .compile_protos(&["proto/greeter.proto"], &["proto"])
        .unwrap();
}
````

Then include the generated code with `tinc::include_proto!("greeter")`. See
[tinc](https://docs.rs/tinc) for how to annotate the protos and serve the generated services.

[`Config`](https://docs.rs/tinc-build/0.2.3/tinc_build/struct.Config.html) changes what is generated. Paths are proto paths with a leading dot, and `"."` means
every message:

````rust,no_run
fn main() {
    tinc_build::Config::new()
        // `BTreeMap` instead of `HashMap` for every map field.
        .btree_map(".")
        // `bytes::Bytes` instead of `Vec<u8>` for these bytes fields.
        .bytes(".greeter.Upload.data")
        // Box a recursive field.
        .boxed(".greeter.Node.child")
        // Accept and write `NaN` and the infinities for this float field.
        .float_with_non_finite_vals(".greeter.Reading.value")
        .compile_protos(&["proto/greeter.proto"], &["proto"])
        .unwrap();
}
````

[`Config::load_fds`](https://docs.rs/tinc-build/0.2.3/tinc_build/Config/fn.load_fds.html) generates from an already compiled `FileDescriptorSet` instead, when
another tool compiles the protos. The set must keep the extension options, so encode it with
source info and imports, as `protoc --include_imports --include_source_info` does.

### License

This project is licensed under the MIT or Apache-2.0 license.
You can choose between one of them if you use this work.

`SPDX-License-Identifier: MIT OR Apache-2.0`
<!-- sync-readme ]] -->
