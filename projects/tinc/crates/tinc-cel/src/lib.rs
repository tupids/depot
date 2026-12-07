//! Currently this is a fully private api used by `tinc` and `tinc-build` to
//! compile and execute [CEL](https://cel.dev/) expressions.
#![cfg_attr(feature = "docs", doc = "## Feature flags")]
#![cfg_attr(feature = "docs", doc = document_features::document_features!())]
//! ## License
//!
//! This project is licensed under the MIT or Apache-2.0 license.
//! You can choose between one of them if you use this work.
//!
//! `SPDX-License-Identifier: MIT OR Apache-2.0`
#![deny(missing_docs)]
#![deny(unsafe_code)]
#![deny(unreachable_pub)]
#![deny(clippy::mod_module_files)]
#![doc(hidden)]

use std::sync::Arc;

use bytes::Bytes;

mod conv;
mod number;
mod ops;
#[cfg(test)]
mod tests;

pub use conv::*;
pub use number::NumberTy;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CelError<'a> {
    #[error("index out of bounds: {0} is out of range for a list of length {1}")]
    IndexOutOfBounds(usize, usize),
    #[error("invalid type for indexing: {0}")]
    IndexWithBadIndex(CelValue<'a>),
    #[error("map key not found: {0:?}")]
    MapKeyNotFound(CelValue<'a>),
    #[error("bad operation: {left} {op} {right}")]
    BadOperation {
        left: CelValue<'a>,
        right: CelValue<'a>,
        op: &'static str,
    },
    #[error("bad unary operation: {op}{value}")]
    BadUnaryOperation {
        op: &'static str,
        value: CelValue<'a>,
    },
    #[error("number out of range when performing {op}")]
    NumberOutOfRange { op: &'static str },
    #[error("bad access when trying to member {member} on {container}")]
    BadAccess {
        member: CelValue<'a>,
        container: CelValue<'a>,
    },
}

#[derive(Clone, Debug)]
pub enum CelString<'a> {
    Owned(Arc<str>),
    Borrowed(&'a str),
}

impl PartialEq for CelString<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.as_ref() == other.as_ref()
    }
}

impl Eq for CelString<'_> {}

impl<'a> From<&'a str> for CelString<'a> {
    fn from(value: &'a str) -> Self {
        CelString::Borrowed(value)
    }
}

impl From<String> for CelString<'_> {
    fn from(value: String) -> Self {
        CelString::Owned(value.into())
    }
}

impl<'a> From<&'a String> for CelString<'a> {
    fn from(value: &'a String) -> Self {
        CelString::Borrowed(value.as_str())
    }
}

impl From<&Arc<str>> for CelString<'static> {
    fn from(value: &Arc<str>) -> Self {
        CelString::Owned(value.clone())
    }
}

impl From<Arc<str>> for CelString<'static> {
    fn from(value: Arc<str>) -> Self {
        CelString::Owned(value)
    }
}

impl AsRef<str> for CelString<'_> {
    fn as_ref(&self) -> &str {
        match self {
            Self::Borrowed(s) => s,
            Self::Owned(s) => s,
        }
    }
}

impl std::ops::Deref for CelString<'_> {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        self.as_ref()
    }
}

#[derive(Clone, Debug)]
pub enum CelBytes<'a> {
    Owned(Bytes),
    Borrowed(&'a [u8]),
}

impl PartialEq for CelBytes<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.as_ref() == other.as_ref()
    }
}

impl Eq for CelBytes<'_> {}

impl<'a> From<&'a [u8]> for CelBytes<'a> {
    fn from(value: &'a [u8]) -> Self {
        CelBytes::Borrowed(value)
    }
}

impl From<Bytes> for CelBytes<'_> {
    fn from(value: Bytes) -> Self {
        CelBytes::Owned(value)
    }
}

impl From<&Bytes> for CelBytes<'_> {
    fn from(value: &Bytes) -> Self {
        CelBytes::Owned(value.clone())
    }
}

impl From<Vec<u8>> for CelBytes<'static> {
    fn from(value: Vec<u8>) -> Self {
        CelBytes::Owned(value.into())
    }
}

impl<'a> From<&'a Vec<u8>> for CelBytes<'a> {
    fn from(value: &'a Vec<u8>) -> Self {
        CelBytes::Borrowed(value.as_slice())
    }
}

impl AsRef<[u8]> for CelBytes<'_> {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Borrowed(s) => s,
            Self::Owned(s) => s,
        }
    }
}

#[derive(Clone, Debug)]
pub enum CelValue<'a> {
    Bool(bool),
    Number(NumberTy),
    String(CelString<'a>),
    Bytes(CelBytes<'a>),
    List(Arc<[CelValue<'a>]>),
    Map(Arc<[(CelValue<'a>, CelValue<'a>)]>),
    Duration(chrono::Duration),
    Timestamp(chrono::DateTime<chrono::FixedOffset>),
    Enum(CelEnum<'a>),
    Null,
}

impl CelValue<'_> {
    /// The raw bytes of a string or bytes value, which CEL compares and searches alike.
    fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            CelValue::String(s) => Some(s.as_bytes()),
            CelValue::Bytes(b) => Some(b.as_ref()),
            _ => None,
        }
    }

    fn as_number(&self) -> Option<NumberTy> {
        match self {
            CelValue::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn to_bool(&self) -> bool {
        match self {
            CelValue::Bool(b) => *b,
            CelValue::Number(n) => *n != 0,
            CelValue::String(s) => !s.is_empty(),
            CelValue::Bytes(b) => !b.as_ref().is_empty(),
            CelValue::List(l) => !l.is_empty(),
            CelValue::Map(m) => !m.is_empty(),
            CelValue::Null => false,
            CelValue::Duration(d) => !d.is_zero(),
            CelValue::Timestamp(t) => t.timestamp_nanos_opt().unwrap_or_default() != 0,
            CelValue::Enum(t) => t.is_valid(),
        }
    }
}

impl PartialOrd for CelValue<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        match (self, other) {
            (CelValue::Number(l), CelValue::Number(r)) => l.partial_cmp(r),
            (CelValue::Duration(l), CelValue::Duration(r)) => l.partial_cmp(r),
            (CelValue::Timestamp(l), CelValue::Timestamp(r)) => l.partial_cmp(r),
            _ => Some(self.as_bytes()?.cmp(other.as_bytes()?)),
        }
    }
}

impl PartialEq for CelValue<'_> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (CelValue::Bool(left), CelValue::Bool(right)) => left == right,
            (CelValue::Duration(left), CelValue::Duration(right)) => left == right,
            (CelValue::Duration(dur), CelValue::Number(seconds))
            | (CelValue::Number(seconds), CelValue::Duration(dur)) => {
                (dur.num_seconds() as f64) + dur.subsec_nanos() as f64 / 1_000_000_000.0 == *seconds
            }
            (CelValue::Timestamp(left), CelValue::Timestamp(right)) => left == right,
            (CelValue::Enum(left), CelValue::Enum(right)) => left == right,
            (CelValue::Enum(enum_), CelValue::Number(value))
            | (CelValue::Number(value), CelValue::Enum(enum_)) => enum_.value == *value,
            (CelValue::List(left), CelValue::List(right)) => left == right,
            (CelValue::Map(left), CelValue::Map(right)) => left == right,
            (CelValue::Number(left), CelValue::Number(right)) => left == right,
            (CelValue::Null, CelValue::Null) => true,
            _ => self
                .as_bytes()
                .zip(other.as_bytes())
                .is_some_and(|(left, right)| left == right),
        }
    }
}

impl std::fmt::Display for CelValue<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CelValue::Bool(b) => b.fmt(f),
            CelValue::Number(n) => n.fmt(f),
            CelValue::String(s) => s.as_ref().fmt(f),
            CelValue::Bytes(b) => std::fmt::Debug::fmt(b.as_ref(), f),
            CelValue::List(l) => f
                .debug_list()
                .entries(l.iter().map(|item| std::fmt::from_fn(move |f| item.fmt(f))))
                .finish(),
            CelValue::Map(m) => f
                .debug_map()
                .entries(m.iter().map(|(key, value)| {
                    (
                        std::fmt::from_fn(move |f| key.fmt(f)),
                        std::fmt::from_fn(move |f| value.fmt(f)),
                    )
                }))
                .finish(),
            CelValue::Null => "null".fmt(f),
            CelValue::Duration(d) => d.fmt(f),
            CelValue::Timestamp(t) => t.fmt(f),
            CelValue::Enum(e) => e.into_string().fmt(f),
        }
    }
}

/// An enum value with the proto path of its type.
#[derive(Debug, Clone)]
pub struct CelEnum<'a> {
    pub tag: CelString<'a>,
    pub value: i32,
    /// The generated code sets this, since it knows the enum's Rust type. tinc-build folds
    /// constants without it and looks the tag up in its own registry.
    pub vtable: Option<&'static EnumVtable>,
}

impl PartialEq for CelEnum<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.tag == other.tag && self.value == other.value
    }
}

impl<'a> CelEnum<'a> {
    pub fn new(tag: CelString<'a>, value: i32) -> CelEnum<'a> {
        CelEnum {
            tag,
            value,
            vtable: None,
        }
    }

    /// The variant's name in the current [`CelMode`], or its number without a vtable.
    pub fn into_string(&self) -> CelValue<'static> {
        self.vtable
            .map(|vt| match CelMode::current() {
                CelMode::Serde => (vt.to_serde)(self.value),
                CelMode::Proto => (vt.to_proto)(self.value),
            })
            .unwrap_or(CelValue::Number(NumberTy::I64(self.value as i64)))
    }

    pub fn is_valid(&self) -> bool {
        self.vtable.is_some_and(|vt| (vt.is_valid)(self.value))
    }
}

/// The functions the generated code provides for one enum type.
#[derive(Debug)]
pub struct EnumVtable {
    pub is_valid: fn(i32) -> bool,
    pub to_serde: fn(i32) -> CelValue<'static>,
    pub to_proto: fn(i32) -> CelValue<'static>,
}

/// The naming of enum values in rendered output: serde names or proto names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CelMode {
    Proto,
    Serde,
}

thread_local! {
    static CEL_MODE: std::cell::Cell<CelMode> = const { std::cell::Cell::new(CelMode::Proto) };
}

impl CelMode {
    pub fn set(self) {
        CEL_MODE.set(self);
    }

    pub fn current() -> CelMode {
        CEL_MODE.get()
    }
}
