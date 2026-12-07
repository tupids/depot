use std::borrow::{Borrow, Cow};
use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

use bytes::Bytes;
use num_traits::ToPrimitive;

use crate::{CelBytes, CelError, CelString, CelValue};

pub trait CelValueConv<'a> {
    fn conv(self) -> CelValue<'a>;
}

impl<'a> CelValueConv<'a> for CelValue<'a> {
    fn conv(self) -> CelValue<'a> {
        self
    }
}

impl<'a> CelValueConv<'a> for &CelValue<'a> {
    fn conv(self) -> CelValue<'a> {
        self.clone()
    }
}

impl CelValueConv<'_> for () {
    fn conv(self) -> CelValue<'static> {
        CelValue::Null
    }
}

impl CelValueConv<'_> for bool {
    fn conv(self) -> CelValue<'static> {
        CelValue::Bool(self)
    }
}

impl<'a> CelValueConv<'a> for &'a str {
    fn conv(self) -> CelValue<'a> {
        CelValue::String(CelString::Borrowed(self))
    }
}

impl<'a> CelValueConv<'a> for &'a String {
    fn conv(self) -> CelValue<'a> {
        self.as_str().conv()
    }
}

impl CelValueConv<'_> for Bytes {
    fn conv(self) -> CelValue<'static> {
        CelValue::Bytes(CelBytes::Owned(self))
    }
}

impl<'a> CelValueConv<'a> for &'a [u8] {
    fn conv(self) -> CelValue<'a> {
        CelValue::Bytes(CelBytes::Borrowed(self))
    }
}

impl<'a, const N: usize> CelValueConv<'a> for &'a [u8; N] {
    fn conv(self) -> CelValue<'a> {
        self.as_slice().conv()
    }
}

impl<'a> CelValueConv<'a> for &'a Vec<u8> {
    fn conv(self) -> CelValue<'a> {
        self.as_slice().conv()
    }
}

impl<'a, T> CelValueConv<'a> for &'a [T]
where
    &'a T: CelValueConv<'a>,
{
    fn conv(self) -> CelValue<'a> {
        CelValue::List(self.iter().map(CelValueConv::conv).collect())
    }
}

impl<'a, T, const N: usize> CelValueConv<'a> for &'a [T; N]
where
    &'a T: CelValueConv<'a>,
{
    fn conv(self) -> CelValue<'a> {
        self.as_slice().conv()
    }
}

impl<'a, T> CelValueConv<'a> for &'a Vec<T>
where
    &'a T: CelValueConv<'a>,
{
    fn conv(self) -> CelValue<'a> {
        self.as_slice().conv()
    }
}

impl<'a, T> CelValueConv<'a> for &T
where
    T: CelValueConv<'a> + Copy,
{
    fn conv(self) -> CelValue<'a> {
        (*self).conv()
    }
}

macro_rules! impl_partial_eq {
    ($($ty:ty),* $(,)?) => {$(
        impl PartialEq<$ty> for CelValue<'_> {
            fn eq(&self, other: &$ty) -> bool {
                self == &other.conv()
            }
        }

        impl PartialEq<CelValue<'_>> for $ty {
            fn eq(&self, other: &CelValue<'_>) -> bool {
                other == self
            }
        }
    )*};
}

impl_partial_eq!(String, i32, i64, f64, f32, Vec<u8>, u32, u64);

impl PartialEq<Bytes> for CelValue<'_> {
    fn eq(&self, other: &Bytes) -> bool {
        self == &other.clone().conv()
    }
}

impl PartialEq<CelValue<'_>> for Bytes {
    fn eq(&self, other: &CelValue<'_>) -> bool {
        other == self
    }
}

pub fn array_access<'a, 'b, T>(
    array: &'a [T],
    idx: impl CelValueConv<'b>,
) -> Result<&'a T, CelError<'b>> {
    let idx = idx.conv();

    match idx.as_number().and_then(|n| n.to_usize()) {
        Some(idx) => array
            .get(idx)
            .ok_or(CelError::IndexOutOfBounds(idx, array.len())),
        None => Err(CelError::IndexWithBadIndex(idx)),
    }
}

pub fn array_contains<'b, T: PartialEq<CelValue<'b>>>(
    array: &[T],
    value: impl CelValueConv<'b>,
) -> bool {
    let value = value.conv();

    array.iter().any(|v| v == &value)
}

/// Turns a CEL value into a key of a Rust map, when it has the key's type.
pub(crate) trait MapKeyCast {
    type Borrow: ToOwned + Eq + Hash + Ord + ?Sized;

    fn make_key<'a>(key: &'a CelValue<'a>) -> Option<Cow<'a, Self::Borrow>>;
}

macro_rules! impl_map_key_cast_number {
    ($($ty:ty => $fn:ident),*) => {$(
        impl MapKeyCast for $ty {
            type Borrow = Self;

            fn make_key<'a>(key: &'a CelValue<'a>) -> Option<Cow<'a, Self>> {
                key.as_number()?.$fn().map(Cow::Owned)
            }
        }
    )*};
}

impl_map_key_cast_number!(i32 => to_i32, u32 => to_u32, i64 => to_i64, u64 => to_u64);

impl MapKeyCast for String {
    type Borrow = str;

    fn make_key<'a>(key: &'a CelValue<'a>) -> Option<Cow<'a, str>> {
        match key {
            CelValue::String(s) => Some(Cow::Borrowed(s.as_ref())),
            _ => None,
        }
    }
}

/// A `HashMap` or `BTreeMap`, the two map types the generated code uses.
pub(crate) trait Map<K, V> {
    fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Ord + ?Sized;
}

impl<K: Hash + Eq, V, S: std::hash::BuildHasher> Map<K, V> for HashMap<K, V, S> {
    fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        HashMap::get(self, key)
    }
}

impl<K: Ord, V> Map<K, V> for BTreeMap<K, V> {
    fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        BTreeMap::get(self, key)
    }
}

#[allow(private_bounds)]
pub fn map_access<'a, 'b, K, V>(
    map: &'a impl Map<K, V>,
    key: impl CelValueConv<'b>,
) -> Result<&'a V, CelError<'b>>
where
    K: MapKeyCast + Borrow<K::Borrow>,
{
    let key = key.conv();

    K::make_key(&key)
        .and_then(|key| map.get(&key))
        .ok_or(CelError::MapKeyNotFound(key))
}

#[allow(private_bounds)]
pub fn map_contains<'b, K, V>(map: &impl Map<K, V>, key: impl CelValueConv<'b>) -> bool
where
    K: MapKeyCast + Borrow<K::Borrow>,
{
    let key = key.conv();

    K::make_key(&key).and_then(|key| map.get(&key)).is_some()
}

pub trait CelBooleanConv {
    fn to_bool(&self) -> bool;
}

impl CelBooleanConv for bool {
    fn to_bool(&self) -> bool {
        *self
    }
}

impl CelBooleanConv for CelValue<'_> {
    fn to_bool(&self) -> bool {
        CelValue::to_bool(self)
    }
}

impl<T: CelBooleanConv> CelBooleanConv for Option<T> {
    fn to_bool(&self) -> bool {
        self.as_ref().is_some_and(CelBooleanConv::to_bool)
    }
}

impl<T: CelBooleanConv + ?Sized> CelBooleanConv for &T {
    fn to_bool(&self) -> bool {
        (**self).to_bool()
    }
}

/// Collections and strings are true when they are not empty.
macro_rules! impl_bool_not_empty {
    ($(<$($generic:ident),*> $ty:ty),* $(,)?) => {$(
        impl<$($generic),*> CelBooleanConv for $ty {
            fn to_bool(&self) -> bool {
                !self.is_empty()
            }
        }
    )*};
}

impl_bool_not_empty!(
    <T> Vec<T>,
    <T> [T],
    <K, V> BTreeMap<K, V>,
    <K, V, S> HashMap<K, V, S>,
    <> str,
    <> String,
    <> Bytes,
);

pub fn to_bool(value: impl CelBooleanConv) -> bool {
    value.to_bool()
}
