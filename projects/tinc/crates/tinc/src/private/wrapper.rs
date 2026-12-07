//! A deserializer wrapper that finishes reading every map and sequence, even after the inner
//! visitor returns early. Recoverable errors are reported to the tracker state, and the input
//! must still be consumed so deserialization can carry on with the next field.

use std::fmt;

use serde::de::{self, IgnoredAny, Visitor};

pub struct DeserializerWrapper<D>(D);

impl<D> DeserializerWrapper<D> {
    pub fn new(deserializer: D) -> Self {
        Self(deserializer)
    }
}

struct DeserializeWrapper<T>(T);

impl<'de, T: de::DeserializeSeed<'de>> de::DeserializeSeed<'de> for DeserializeWrapper<T> {
    type Value = T::Value;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<T::Value, D::Error> {
        self.0.deserialize(DeserializerWrapper(deserializer))
    }
}

struct WrappedVisitor<V>(V);

macro_rules! forward_deserialize {
    ($($method:ident($($arg:ident: $ty:ty),*)),* $(,)?) => {$(
        fn $method<V: Visitor<'de>>(self, $($arg: $ty,)* visitor: V) -> Result<V::Value, D::Error> {
            self.0.$method($($arg,)* WrappedVisitor(visitor))
        }
    )*};
}

impl<'de, D: de::Deserializer<'de>> de::Deserializer<'de> for DeserializerWrapper<D> {
    type Error = D::Error;

    forward_deserialize!(
        deserialize_any(),
        deserialize_bool(),
        deserialize_i8(),
        deserialize_i16(),
        deserialize_i32(),
        deserialize_i64(),
        deserialize_i128(),
        deserialize_u8(),
        deserialize_u16(),
        deserialize_u32(),
        deserialize_u64(),
        deserialize_u128(),
        deserialize_f32(),
        deserialize_f64(),
        deserialize_char(),
        deserialize_str(),
        deserialize_string(),
        deserialize_bytes(),
        deserialize_byte_buf(),
        deserialize_option(),
        deserialize_unit(),
        deserialize_unit_struct(name: &'static str),
        deserialize_newtype_struct(name: &'static str),
        deserialize_seq(),
        deserialize_tuple(len: usize),
        deserialize_tuple_struct(name: &'static str, len: usize),
        deserialize_map(),
        deserialize_struct(name: &'static str, fields: &'static [&'static str]),
        deserialize_enum(name: &'static str, variants: &'static [&'static str]),
        deserialize_identifier(),
        deserialize_ignored_any(),
    );

    fn is_human_readable(&self) -> bool {
        self.0.is_human_readable()
    }
}

macro_rules! forward_visit {
    ($($method:ident($($ty:ty)?)),* $(,)?) => {$(
        fn $method<E: de::Error>(self $(, v: $ty)?) -> Result<V::Value, E> {
            self.0.$method($(forward_visit!(@arg v $ty))?)
        }
    )*};
    (@arg $v:ident $ty:ty) => { $v };
}

impl<'de, V: Visitor<'de>> Visitor<'de> for WrappedVisitor<V> {
    type Value = V::Value;

    forward_visit!(
        visit_bool(bool),
        visit_i8(i8),
        visit_i16(i16),
        visit_i32(i32),
        visit_i64(i64),
        visit_i128(i128),
        visit_u8(u8),
        visit_u16(u16),
        visit_u32(u32),
        visit_u64(u64),
        visit_u128(u128),
        visit_f32(f32),
        visit_f64(f64),
        visit_char(char),
        visit_str(&str),
        visit_borrowed_str(&'de str),
        visit_string(String),
        visit_bytes(&[u8]),
        visit_borrowed_bytes(&'de [u8]),
        visit_byte_buf(Vec<u8>),
        visit_none(),
        visit_unit(),
    );

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.0.expecting(formatter)
    }

    fn visit_some<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<V::Value, D::Error> {
        self.0.visit_some(DeserializerWrapper(deserializer))
    }

    fn visit_newtype_struct<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<V::Value, D::Error> {
        self.0
            .visit_newtype_struct(DeserializerWrapper(deserializer))
    }

    fn visit_enum<A: de::EnumAccess<'de>>(self, data: A) -> Result<V::Value, A::Error> {
        self.0.visit_enum(EnumAccessWrapper(data))
    }

    fn visit_seq<A: de::SeqAccess<'de>>(self, seq: A) -> Result<V::Value, A::Error> {
        let mut seq = SeqAccessWrapper(seq);
        let result = self.0.visit_seq(&mut seq);

        IgnoredAny.visit_seq(seq.0).ok();
        result
    }

    fn visit_map<A: de::MapAccess<'de>>(self, access: A) -> Result<V::Value, A::Error> {
        let mut access = MapAccessWrapper {
            access,
            state: MapState::Key,
        };

        let result = self.0.visit_map(&mut access);

        // A visitor that stopped between a key and its value leaves the value to skip first.
        if matches!(access.state, MapState::Value)
            && access.access.next_value::<IgnoredAny>().is_err()
        {
            return result;
        }

        IgnoredAny.visit_map(access.access).ok();
        result
    }
}

struct SeqAccessWrapper<A>(A);

impl<'de, A: de::SeqAccess<'de>> de::SeqAccess<'de> for SeqAccessWrapper<A> {
    type Error = A::Error;

    fn next_element_seed<T: de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, A::Error> {
        self.0.next_element_seed(DeserializeWrapper(seed))
    }

    fn size_hint(&self) -> Option<usize> {
        self.0.size_hint()
    }
}

enum MapState {
    Key,
    Value,
    Finished,
}

struct MapAccessWrapper<A> {
    access: A,
    state: MapState,
}

impl<'de, A: de::MapAccess<'de>> de::MapAccess<'de> for &mut MapAccessWrapper<A> {
    type Error = A::Error;

    fn next_key_seed<K: de::DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, A::Error> {
        match self.state {
            MapState::Key => {
                let key = self.access.next_key_seed(DeserializeWrapper(seed));

                self.state = if matches!(key, Ok(None)) {
                    MapState::Finished
                } else {
                    MapState::Value
                };

                key
            }
            MapState::Value => Err(de::Error::custom("invalid call to next_key_seed")),
            MapState::Finished => Ok(None),
        }
    }

    fn next_value_seed<V: de::DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, A::Error> {
        match self.state {
            MapState::Value => {
                self.state = MapState::Key;
                self.access.next_value_seed(DeserializeWrapper(seed))
            }
            MapState::Key | MapState::Finished => {
                Err(de::Error::custom("invalid call to next_value_seed"))
            }
        }
    }

    fn size_hint(&self) -> Option<usize> {
        self.access.size_hint()
    }
}

struct EnumAccessWrapper<A>(A);

impl<'de, A: de::EnumAccess<'de>> de::EnumAccess<'de> for EnumAccessWrapper<A> {
    type Error = A::Error;
    type Variant = A::Variant;

    fn variant_seed<V: de::DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, A::Variant), A::Error> {
        self.0.variant_seed(DeserializeWrapper(seed))
    }
}
