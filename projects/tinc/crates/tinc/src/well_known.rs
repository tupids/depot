//! Well known protobuf types, as the generated code names them.
//!
//! The wrapper types and `Empty` map to plain Rust types, the rest come from `prost_types`.

pub use prost_types::*;

/// Protobuf `google.protobuf.Empty`
pub type Empty = ();
/// Protobuf `google.protobuf.BoolValue`
pub type BoolValue = bool;
/// Protobuf `google.protobuf.Int32Value`
pub type Int32Value = i32;
/// Protobuf `google.protobuf.Int64Value`
pub type Int64Value = i64;
/// Protobuf `google.protobuf.UInt32Value`
pub type UInt32Value = u32;
/// Protobuf `google.protobuf.UInt64Value`
pub type UInt64Value = u64;
/// Protobuf `google.protobuf.FloatValue`
pub type FloatValue = f32;
/// Protobuf `google.protobuf.DoubleValue`
pub type DoubleValue = f64;
/// Protobuf `google.protobuf.StringValue`
pub type StringValue = std::string::String;
/// Protobuf `google.protobuf.BytesValue`
pub type BytesValue = bytes::Bytes;
