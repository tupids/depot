//! The code generator for [`tinc`](https://crates.io/crates/tinc).
#![cfg_attr(feature = "docs", doc = "## Feature flags")]
#![cfg_attr(feature = "docs", doc = document_features::document_features!())]
//! ## Usage
//!
//! In your `build.rs`:
//!
//! ```rust,no_run
//! # #[allow(clippy::needless_doctest_main)]
//! fn main() {
//!     tinc_build::Config::new()
//!         .compile_protos(&["proto/greeter.proto"], &["proto"])
//!         .unwrap();
//! }
//! ```
//!
//! Then include the generated code with `tinc::include_proto!("greeter")`. See
//! [tinc](https://docs.rs/tinc) for how to annotate the protos and serve the generated services.
//!
//! [`Config`] changes what is generated. Paths are proto paths with a leading dot, and `"."` means
//! every message:
//!
//! ```rust,no_run
//! # #[allow(clippy::needless_doctest_main)]
//! fn main() {
//!     tinc_build::Config::new()
//!         // `BTreeMap` instead of `HashMap` for every map field.
//!         .btree_map(".")
//!         // `bytes::Bytes` instead of `Vec<u8>` for these bytes fields.
//!         .bytes(".greeter.Upload.data")
//!         // Box a recursive field.
//!         .boxed(".greeter.Node.child")
//!         // Accept and write `NaN` and the infinities for this float field.
//!         .float_with_non_finite_vals(".greeter.Reading.value")
//!         .compile_protos(&["proto/greeter.proto"], &["proto"])
//!         .unwrap();
//! }
//! ```
//!
//! [`Config::load_fds`] generates from an already compiled `FileDescriptorSet` instead, when
//! another tool compiles the protos. The set must keep the extension options, so encode it with
//! source info and imports, as `protoc --include_imports --include_source_info` does.
//!
//! ## License
//!
//! This project is licensed under the MIT or Apache-2.0 license.
//! You can choose between one of them if you use this work.
//!
//! `SPDX-License-Identifier: MIT OR Apache-2.0`
#![cfg_attr(docsrs, feature(doc_cfg))]
#![deny(missing_docs)]
#![deny(unsafe_code)]
#![deny(unreachable_pub)]
#![deny(clippy::mod_module_files)]

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::Context;
use codegen::AttributeTarget;
use extern_paths::ExternPaths;
use quote::{ToTokens, quote};
use syn::parse_quote;
use types::{ProtoPath, ProtoTypeRegistry};

use crate::path_set::PathSet;

mod codegen;
mod extern_paths;
mod path_set;

mod prost_explore;
mod types;

#[allow(clippy::all, unreachable_pub, missing_docs)]
mod pb {
    include!(concat!(env!("OUT_DIR"), "/tinc.rs"));
}

#[derive(Default, Debug)]
struct PathConfigs {
    btree_maps: Vec<String>,
    bytes: Vec<String>,
    boxed: Vec<String>,
    floats_with_non_finite_vals: PathSet,
}

/// A config for configuring how tinc builds / generates code.
#[derive(Debug)]
pub struct Config {
    disable_tinc_include: bool,
    root_module: bool,
    paths: PathConfigs,
    extern_paths: ExternPaths,
    out_dir: PathBuf,
}

impl Config {
    /// Make a new config that writes to `OUT_DIR`.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self::new_with_out_dir(std::env::var_os("OUT_DIR").expect("OUT_DIR not set"))
    }

    /// Make a new config that writes to `out_dir`.
    pub fn new_with_out_dir(out_dir: impl Into<PathBuf>) -> Self {
        Self {
            disable_tinc_include: false,
            paths: PathConfigs::default(),
            extern_paths: ExternPaths::new(),
            root_module: true,
            out_dir: out_dir.into(),
        }
    }

    /// Disable tinc auto-include. By default tinc will add its own
    /// annotations into the include path of the proto compiler.
    pub fn disable_tinc_include(&mut self) -> &mut Self {
        self.disable_tinc_include = true;
        self
    }

    /// Disable the root module generation
    /// which allows for `tinc::include_protos!()` without
    /// providing a package.
    pub fn disable_root_module(&mut self) -> &mut Self {
        self.root_module = false;
        self
    }

    /// Specify a path to generate a `BTreeMap` instead of a `HashMap` for proto map.
    pub fn btree_map(&mut self, path: impl std::fmt::Display) -> &mut Self {
        self.paths.btree_maps.push(path.to_string());
        self
    }

    /// Specify a path to generate `bytes::Bytes` instead of `Vec<u8>` for proto bytes.
    pub fn bytes(&mut self, path: impl std::fmt::Display) -> &mut Self {
        self.paths.bytes.push(path.to_string());
        self
    }

    /// Specify a path to wrap around a `Box` instead of including it directly into the struct.
    pub fn boxed(&mut self, path: impl std::fmt::Display) -> &mut Self {
        self.paths.boxed.push(path.to_string());
        self
    }

    /// Specify a path to float/double field (or derivative, like repeated float/double)
    /// that must use serializer/deserializer with non-finite values support (NaN/Infinity).
    pub fn float_with_non_finite_vals(&mut self, path: impl std::fmt::Display) -> &mut Self {
        self.paths.floats_with_non_finite_vals.insert(path);
        self
    }

    /// Compile and generate all the protos with the includes.
    pub fn compile_protos(
        &mut self,
        protos: &[impl AsRef<Path>],
        includes: &[impl AsRef<Path>],
    ) -> anyhow::Result<()> {
        let mut includes = includes.iter().map(|i| i.as_ref()).collect::<Vec<_>>();

        {
            let tinc_out = self.out_dir.join("tinc");

            std::fs::create_dir_all(&tinc_out).context("failed to create tinc directory")?;
            std::fs::write(
                tinc_out.join("annotations.proto"),
                include_str!("../annotations.proto"),
            )
            .context("failed to write tinc_annotations.rs")?;
            includes.push(&self.out_dir);
        }

        // Encoded by protox itself, since prost-types drops the extension options that hold tinc's
        // annotations.
        let mut compiler = protox::Compiler::new(includes).context("failed to compile protos")?;

        compiler
            .include_source_info(true)
            .include_imports(true)
            .open_files(protos)
            .context("failed to compile protos")?;
        let fds = compiler.encode_file_descriptor_set();

        self.load_fds(fds.as_slice())
    }

    /// Generate tinc code based on a precompiled FileDescriptorSet.
    pub fn load_fds(&mut self, fds: impl bytes::Buf) -> anyhow::Result<()> {
        let pool = prost_reflect::DescriptorPool::decode(fds).context("failed to add tonic fds")?;
        let mut registry = ProtoTypeRegistry::new(
            self.extern_paths.clone(),
            self.paths.floats_with_non_finite_vals.clone(),
        );
        prost_explore::Extensions::new(&pool)
            .process(&mut registry)
            .context("failed to process extensions")?;

        let mut config = prost_build::Config::new();
        // tinc re-exports prost_types for the well-known types, through `extern_paths` below, so
        // prost-build must not map them on its own.
        config.compile_well_known_types();
        config.btree_map(&self.paths.btree_maps);
        config.bytes(&self.paths.bytes);
        for path in &self.paths.boxed {
            config.boxed(path);
        }

        for (proto, rust) in self.extern_paths.paths() {
            let proto = if proto.starts_with('.') {
                proto.to_string()
            } else {
                format!(".{proto}")
            };

            config.extern_path(proto, rust.to_token_stream().to_string());
        }

        let mut packages = codegen::generate_modules(&registry)?;

        for package in packages.values_mut() {
            for (target, path, attribute) in std::mem::take(&mut package.attributes.0) {
                let attribute = attribute.to_token_stream().to_string();

                match target {
                    AttributeTarget::Message => config.message_attribute(path, attribute),
                    AttributeTarget::Enum => config.enum_attribute(path, attribute),
                    AttributeTarget::Field => config.field_attribute(path, attribute),
                };
            }

            for service in &package.services {
                package
                    .extra_items
                    .extend(tonic_modules(service, &registry));
            }
        }

        // prost-build appends to existing package files, so earlier runs are cleared first.
        for package in packages.keys() {
            match std::fs::remove_file(self.out_dir.join(format!("{package}.rs"))) {
                Err(err) if err.kind() != ErrorKind::NotFound => {
                    return Err(anyhow::anyhow!(err).context("remove"));
                }
                _ => {}
            }
        }

        let fds = prost_types::FileDescriptorSet {
            file: pool.file_descriptor_protos().cloned().collect(),
        };

        std::fs::write(
            self.out_dir.join("tinc.fd.bin"),
            prost::Message::encode_to_vec(&fds),
        )
        .context("write fds")?;
        config.compile_fds(fds).context("prost compile")?;

        for (package, module) in &mut packages {
            let path = self.out_dir.join(format!("{package}.rs"));

            write_module(&path, std::mem::take(&mut module.extra_items))
                .with_context(|| package.to_string())?;
        }

        if self.root_module {
            write_root_module(&self.out_dir, packages.keys())?;
        }

        Ok(())
    }
}

/// The tonic client and server modules of `service`, with codecs that validate requests.
fn tonic_modules(
    service: &codegen::ProcessedService,
    registry: &ProtoTypeRegistry,
) -> [syn::Item; 2] {
    let rust_type = |io: &types::ProtoServiceMethodIo| {
        registry
            .resolve_rust_path(&service.full_name, io.value_type().proto_path())
            .expect("method type not found")
            .to_token_stream()
            .to_string()
    };

    let make_service = |is_client: bool| {
        let mut builder = tonic_build::manual::Service::builder()
            .name(&service.name)
            .package(&service.package);
        if !service.comments.is_empty() {
            builder = builder.comment(service.comments.to_string());
        }

        for (name, method) in &service.methods {
            let codec_path = match method.codec_path.as_ref().filter(|_| !is_client) {
                Some(codec_path) => {
                    let path =
                        codegen::utils::get_common_import_path(&service.full_name, codec_path);
                    quote!(#path::<::tinc::reexports::tonic_prost::ProstCodec<_, _>>)
                }
                None => quote!(::tinc::reexports::tonic_prost::ProstCodec),
            };

            let mut method_builder = tonic_build::manual::Method::builder()
                .input_type(rust_type(&method.input))
                .output_type(rust_type(&method.output))
                .codec_path(codec_path.to_string())
                .name(codegen::prost_sanatize::to_snake(name))
                .route_name(name);
            if method.input.is_stream() {
                method_builder = method_builder.client_streaming();
            }

            if method.output.is_stream() {
                method_builder = method_builder.server_streaming();
            }

            if !method.comments.is_empty() {
                method_builder = method_builder.comment(method.comments.to_string());
            }

            builder = builder.method(method_builder.build());
        }

        builder.build()
    };

    let mut code_gen = tonic_build::CodeGenBuilder::new();

    code_gen.emit_package(true).build_transport(true);
    let with_tonic_import = |tokens| {
        let mut module: syn::ItemMod = syn::parse2(tokens).expect("tonic generates a module");

        module
            .content
            .as_mut()
            .expect("tonic generates an inline module")
            .1
            .insert(
                0,
                parse_quote!(
                    use ::tinc::reexports::tonic;
                ),
            );
        syn::Item::Mod(module)
    };

    [
        with_tonic_import(code_gen.generate_client(&make_service(true), "")),
        with_tonic_import(code_gen.generate_server(&make_service(false), "")),
    ]
}

/// Writes `___root_module.rs`, which nests a module per package segment around each package's
/// file, for `tinc::include_protos!()`.
fn write_root_module<'a>(
    out_dir: &Path,
    packages: impl Iterator<Item = &'a ProtoPath>,
) -> anyhow::Result<()> {
    #[derive(Default)]
    struct Module<'a> {
        proto_path: Option<&'a ProtoPath>,
        children: BTreeMap<&'a str, Module<'a>>,
    }

    impl ToTokens for Module<'_> {
        fn to_tokens(&self, tokens: &mut proc_macro2::TokenStream) {
            let include = self.proto_path.map(|path| {
                let path = path.as_ref();

                quote!(include!(concat!(#path, ".rs"));)
            });

            let children = self.children.iter().map(|(part, child)| {
                let ident = syn::Ident::new(
                    &codegen::prost_sanatize::to_snake(part),
                    proc_macro2::Span::call_site(),
                );
                quote! {
                    #[allow(clippy::all)]
                    pub mod #ident {
                        #child
                    }
                }
            });

            quote!(#include #(#children)*).to_tokens(tokens);
        }
    }

    let mut root = Module::default();

    for package in packages {
        let mut module = &mut root;

        for part in package.split('.') {
            module = module.children.entry(part).or_default();
        }

        module.proto_path = Some(package);
    }

    let file: syn::File = parse_quote!(#root);

    std::fs::write(
        out_dir.join("___root_module.rs"),
        prettyplease::unparse(&file),
    )
    .context("write root module")
}

/// Appends `items` to the module file prost-build wrote, or creates it.
fn write_module(path: &Path, items: Vec<syn::Item>) -> anyhow::Result<()> {
    let mut file = match std::fs::read_to_string(path) {
        Ok(content) => syn::parse_file(&content).context("parse")?,
        Err(err) if err.kind() == ErrorKind::NotFound => syn::parse_quote!(),
        Err(err) => return Err(anyhow::anyhow!(err).context("read")),
    };

    file.items.extend(items);
    std::fs::write(path, prettyplease::unparse(&file)).context("write")
}
