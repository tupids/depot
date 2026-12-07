//! Derive Macro helpers for `tinc`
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

use proc_macro::TokenStream;

mod message_tracker;

/// `Tracker` is used to track field presence when doing JSON deserialization.
/// This macro will generate the tracker for the given structure.
/// ## Container Opts
/// - `crate = "..."`: The path to the `tinc` crate, by default `::tinc`.
/// - `tagged`: Can only be used on enums to denote a tagged enum, default is false.
/// ## Field / Variant Opts
/// - `enum = "..."`: Reads the `i32` values of the field as this enum.
/// - `oneof`: The field should be treated as a oneof.
/// - `with_non_finite_values`: The float values of the field also accept `NaN` and `Infinity`.
#[proc_macro_derive(Tracker, attributes(tinc))]
pub fn derive_message_tracker(input: TokenStream) -> TokenStream {
    message_tracker::derive_message_tracker(input.into()).into()
}
