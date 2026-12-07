//! Values read in one piece, with nothing nested to track: scalars, enums, bytes, floats that may
//! be non-finite, and the well-known types. One [`LeafTracker`] serves all of them.

use std::collections::{BTreeMap, HashMap};
use std::marker::PhantomData;

use base64::Engine;
use num_traits::{Float, FromPrimitive, ToPrimitive};
use serde::de::{DeserializeOwned, DeserializeSeed};
use serde::ser::Error as _;
use serde::{Deserialize, Serialize, Serializer};

use super::{DeserializeHelper, Expected, Tracker, TrackerFor};

/// Reads a leaf value into its target.
pub trait Leaf {
    type Target: Expected + Default;

    fn read<'de, D: serde::Deserializer<'de>>(
        target: &mut Self::Target,
        de: D,
    ) -> Result<(), D::Error>;
}

pub struct LeafTracker<T>(PhantomData<T>);

impl<T> std::fmt::Debug for LeafTracker<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LeafTracker<{}>", std::any::type_name::<T>())
    }
}

impl<T> Default for LeafTracker<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: Leaf> Tracker for LeafTracker<T> {
    type Target = T::Target;

    fn allow_duplicates(&self) -> bool {
        false
    }
}

impl<'de, T: Leaf> DeserializeSeed<'de> for DeserializeHelper<'_, LeafTracker<T>> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
        T::read(self.value, de)
    }
}

macro_rules! impl_primitive_leaf {
    ($($ty:ty),*) => {$(
        impl Leaf for $ty {
            type Target = $ty;

            fn read<'de, D: serde::Deserializer<'de>>(target: &mut $ty, de: D) -> Result<(), D::Error> {
                *target = <$ty>::deserialize(de)?;
                Ok(())
            }
        }

        impl TrackerFor for $ty {
            type Tracker = LeafTracker<$ty>;
        }

        impl Expected for $ty {
            fn expecting(formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(formatter, stringify!($ty))
            }
        }
    )*};
}

impl_primitive_leaf!(String, bool, u32, u64, i32, i64, f32, f64);

/// A proto enum stored as its `i32` number and read by the name or number `E` accepts.
pub struct Enum<E>(PhantomData<E>);

impl<E: DeserializeOwned + Into<i32>> Leaf for Enum<E> {
    type Target = i32;

    fn read<'de, D: serde::Deserializer<'de>>(target: &mut i32, de: D) -> Result<(), D::Error> {
        *target = E::deserialize(de)?.into();
        Ok(())
    }
}

impl<E: DeserializeOwned + Into<i32>> TrackerFor for Enum<E> {
    type Tracker = LeafTracker<Self>;
}

/// A float that also reads the strings `NaN`, `Infinity` and `-Infinity`.
pub struct FloatWithNonFinite<F>(PhantomData<F>);

impl<F: Float + FromPrimitive + Expected + Default> Leaf for FloatWithNonFinite<F> {
    type Target = F;

    fn read<'de, D: serde::Deserializer<'de>>(target: &mut F, de: D) -> Result<(), D::Error> {
        struct Visitor<F>(PhantomData<F>);

        macro_rules! visit_number {
            ($($visit:ident($ty:ty) => $from:ident),*) => {$(
                fn $visit<E: serde::de::Error>(self, v: $ty) -> Result<F, E> {
                    F::$from(v).ok_or_else(|| E::custom(format!("unable to extract float-type from {v}")))
                }
            )*};
        }

        impl<F: Float + FromPrimitive + Expected> serde::de::Visitor<'_> for Visitor<F> {
            type Value = F;

            visit_number!(
                visit_f32(f32) => from_f32, visit_f64(f64) => from_f64,
                visit_u8(u8) => from_u8, visit_u16(u16) => from_u16, visit_u32(u32) => from_u32, visit_u64(u64) => from_u64,
                visit_i8(i8) => from_i8, visit_i16(i16) => from_i16, visit_i32(i32) => from_i32, visit_i64(i64) => from_i64
            );

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                F::expecting(formatter)
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<F, E> {
                match v {
                    "Infinity" => Ok(F::infinity()),
                    "-Infinity" => Ok(F::neg_infinity()),
                    "NaN" => Ok(F::nan()),
                    _ => Err(E::custom(format!("unrecognized floating string: {v}"))),
                }
            }
        }

        *target = de.deserialize_any(Visitor(PhantomData))?;
        Ok(())
    }
}

impl<F: Float + FromPrimitive + Expected + Default> TrackerFor for FloatWithNonFinite<F> {
    type Tracker = LeafTracker<Self>;
}

/// Reads base64, accepting both the standard and the URL-safe alphabet, padded or not.
struct Base64Visitor;

impl serde::de::Visitor<'_> for Base64Visitor {
    type Value = Vec<u8>;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "bytes")
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Vec<u8>, E> {
        let alphabet = if v.contains(['-', '_']) {
            &base64::alphabet::URL_SAFE
        } else {
            &base64::alphabet::STANDARD
        };

        let config = base64::engine::GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent);
        base64::engine::GeneralPurpose::new(alphabet, config)
            .decode(v)
            .map_err(E::custom)
    }
}

macro_rules! impl_bytes_leaf {
    ($($ty:ty),*) => {$(
        impl Leaf for $ty {
            type Target = $ty;

            fn read<'de, D: serde::Deserializer<'de>>(target: &mut $ty, de: D) -> Result<(), D::Error> {
                *target = de.deserialize_str(Base64Visitor)?.into();
                Ok(())
            }
        }

        impl TrackerFor for $ty {
            type Tracker = LeafTracker<$ty>;
        }

        impl Expected for $ty {
            fn expecting(formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(formatter, "bytes")
            }
        }
    )*};
}

impl_bytes_leaf!(Vec<u8>, bytes::Bytes);

/// A tracker whose target the raw request body can fill.
pub trait BytesLikeTracker: Tracker {
    fn set_target(&mut self, target: &mut Self::Target, buf: impl bytes::Buf);
}

impl BytesLikeTracker for LeafTracker<Vec<u8>> {
    fn set_target(&mut self, target: &mut Vec<u8>, buf: impl bytes::Buf) {
        target.clear();
        bytes::BufMut::put(target, buf);
    }
}

impl BytesLikeTracker for LeafTracker<bytes::Bytes> {
    fn set_target(&mut self, target: &mut bytes::Bytes, mut buf: impl bytes::Buf) {
        *target = buf.copy_to_bytes(buf.remaining());
    }
}

/// Field kinds whose JSON form differs from the plain `Serialize` of their Rust type.
pub struct WellKnown;
/// Floats that may be NaN or infinite, written as strings.
pub struct NonFinite;

/// Rewrites a field type so its leaves are read as kind `K`: `Vec<i32>` with [`Enum<E>`] becomes
/// `Vec<Enum<E>>`. The tracker derive uses it on fields marked as enums or non-finite floats.
pub trait AsLeaf<K> {
    type Target;
}

impl<E> AsLeaf<Enum<E>> for i32 {
    type Target = Enum<E>;
}

impl AsLeaf<NonFinite> for f32 {
    type Target = FloatWithNonFinite<f32>;
}

impl AsLeaf<NonFinite> for f64 {
    type Target = FloatWithNonFinite<f64>;
}

impl<K, T: AsLeaf<K>> AsLeaf<K> for Option<T> {
    type Target = Option<T::Target>;
}

impl<K, T: AsLeaf<K>> AsLeaf<K> for Vec<T> {
    type Target = Vec<T::Target>;
}

impl<K, Key, V: AsLeaf<K>> AsLeaf<K> for BTreeMap<Key, V> {
    type Target = BTreeMap<Key, V::Target>;
}

impl<K, Key, V: AsLeaf<K>, S> AsLeaf<K> for HashMap<Key, V, S> {
    type Target = HashMap<Key, V::Target, S>;
}

/// Serializes a field of kind `K`, reaching through options, lists and maps to the leaves.
pub trait SerializeAs<K> {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error>;
}

/// The generated code passes this to `#[serde(serialize_with)]`.
pub fn serialize_as<K, V: SerializeAs<K>, S: Serializer>(
    value: &V,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    value.serialize_as(serializer)
}

/// Lends `Serialize` to a [`SerializeAs`] value, for the serializer's collection helpers.
pub(crate) struct Via<'a, K, T: ?Sized>(pub &'a T, PhantomData<K>);

impl<'a, K, T: ?Sized> Via<'a, K, T> {
    pub(crate) fn new(value: &'a T) -> Self {
        Self(value, PhantomData)
    }
}

impl<K, T: SerializeAs<K> + ?Sized> Serialize for Via<'_, K, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize_as(serializer)
    }
}

impl<K, T: SerializeAs<K>> SerializeAs<K> for Option<T> {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Some(value) => serializer.serialize_some(&Via::<K, T>::new(value)),
            None => serializer.serialize_none(),
        }
    }
}

impl<K, T: SerializeAs<K>> SerializeAs<K> for Vec<T> {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter().map(Via::<K, T>::new))
    }
}

impl<K, Key: Serialize, V: SerializeAs<K>> SerializeAs<K> for BTreeMap<Key, V> {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(
            self.iter()
                .map(|(key, value)| (key, Via::<K, V>::new(value))),
        )
    }
}

impl<K, Key: Serialize, V: SerializeAs<K>, H> SerializeAs<K> for HashMap<Key, V, H> {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(
            self.iter()
                .map(|(key, value)| (key, Via::<K, V>::new(value))),
        )
    }
}

impl<E: Serialize + TryFrom<i32>> SerializeAs<Enum<E>> for i32 {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        E::try_from(*self)
            .map_err(|_| S::Error::custom("invalid enum value"))?
            .serialize(serializer)
    }
}

fn serialize_float<F: Float + ToPrimitive, S: Serializer>(
    value: F,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if value.is_nan() {
        serializer.serialize_str("NaN")
    } else if value.is_infinite() {
        serializer.serialize_str(if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        })
    } else {
        serializer.serialize_f64(value.to_f64().unwrap_or_default())
    }
}

impl SerializeAs<NonFinite> for f32 {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serialize_float(*self, serializer)
    }
}

impl SerializeAs<NonFinite> for f64 {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serialize_float(*self, serializer)
    }
}

impl SerializeAs<WellKnown> for Vec<u8> {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(self))
    }
}

impl SerializeAs<WellKnown> for bytes::Bytes {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(self))
    }
}
