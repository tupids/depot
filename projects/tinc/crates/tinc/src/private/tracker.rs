use std::collections::{BTreeMap, HashMap};
use std::marker::PhantomData;

use serde::de::DeserializeSeed;

/// Records which parts of a value were present in the input.
pub trait Tracker {
    type Target: Expected;

    fn allow_duplicates(&self) -> bool;
}

pub trait TrackerFor {
    type Tracker: Tracker;
}

/// A tracker that wraps the tracker the generated code fills in.
pub trait TrackerWrapper: Tracker {
    type Tracker: Tracker;
}

/// Describes a type in serde's "invalid type, expected ..." messages.
pub trait Expected {
    fn expecting(formatter: &mut std::fmt::Formatter) -> std::fmt::Result;
}

/// The value half of a map entry, a newtype variant or a whole document, read at most once.
pub trait DeserializeContent<'de>: Sized {
    type Error: serde::de::Error;

    fn deserialize<T: serde::Deserialize<'de>>(self) -> Result<T, Self::Error> {
        self.deserialize_seed(PhantomData)
    }

    fn deserialize_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Self::Error>;
}

/// Pairs a value with its tracker. Each tracker kind implements `DeserializeSeed` for it.
pub struct DeserializeHelper<'a, T: Tracker> {
    pub value: &'a mut T::Target,
    pub tracker: &'a mut T,
}

pub trait TrackerDeserializer<'de>: Tracker + Sized {
    fn deserialize<D: DeserializeContent<'de>>(
        &mut self,
        value: &mut Self::Target,
        deserializer: D,
    ) -> Result<(), D::Error>;
}

impl<'de, T: Tracker> TrackerDeserializer<'de> for T
where
    for<'a> DeserializeHelper<'a, T>: DeserializeSeed<'de, Value = ()>,
{
    fn deserialize<D: DeserializeContent<'de>>(
        &mut self,
        value: &mut T::Target,
        deserializer: D,
    ) -> Result<(), D::Error> {
        deserializer.deserialize_seed(DeserializeHelper {
            value,
            tracker: self,
        })
    }
}

pub(crate) struct MapAccessValueDeserializer<'a, T> {
    pub map: &'a mut T,
    pub deserialized: &'a mut bool,
}

impl<'de, M: serde::de::MapAccess<'de>> DeserializeContent<'de>
    for MapAccessValueDeserializer<'_, M>
{
    type Error = M::Error;

    fn deserialize_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, M::Error> {
        if *self.deserialized {
            return Err(serde::de::Error::custom(
                "invalid state: field already deserialized",
            ));
        }

        *self.deserialized = true;
        self.map.next_value_seed(seed)
    }
}

pub(crate) struct SerdeDeserializer<D>(pub D);

impl<'de, D: serde::Deserializer<'de>> DeserializeContent<'de> for SerdeDeserializer<D> {
    type Error = D::Error;

    fn deserialize_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, D::Error> {
        seed.deserialize(self.0)
    }
}

impl<T: Tracker> Tracker for Box<T> {
    type Target = Box<T::Target>;

    fn allow_duplicates(&self) -> bool {
        self.as_ref().allow_duplicates()
    }
}

impl<T: TrackerFor> TrackerFor for Box<T> {
    type Tracker = Box<T::Tracker>;
}

impl<T: TrackerWrapper> TrackerWrapper for Box<T> {
    type Tracker = T::Tracker;
}

impl<'de, T: Tracker> DeserializeSeed<'de> for DeserializeHelper<'_, Box<T>>
where
    for<'a> DeserializeHelper<'a, T>: DeserializeSeed<'de, Value = ()>,
{
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
        DeserializeHelper {
            value: self.value.as_mut(),
            tracker: self.tracker.as_mut(),
        }
        .deserialize(de)
    }
}

impl<V: Expected> Expected for Box<V> {
    fn expecting(formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        V::expecting(formatter)
    }
}

impl<V: Expected> Expected for Option<V> {
    fn expecting(formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "an optional `")?;
        V::expecting(formatter)?;
        write!(formatter, "`")
    }
}

impl<V: Expected> Expected for Vec<V> {
    fn expecting(formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "a sequence of `")?;
        V::expecting(formatter)?;
        write!(formatter, "`s")
    }
}

fn expecting_map<K: Expected, V: Expected>(
    formatter: &mut std::fmt::Formatter,
) -> std::fmt::Result {
    write!(formatter, "a map of `")?;
    K::expecting(formatter)?;
    write!(formatter, "`s to `")?;
    V::expecting(formatter)?;
    write!(formatter, "`s")
}

impl<K: Expected, V: Expected> Expected for BTreeMap<K, V> {
    fn expecting(formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        expecting_map::<K, V>(formatter)
    }
}

impl<K: Expected, V: Expected, S> Expected for HashMap<K, V, S> {
    fn expecting(formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        expecting_map::<K, V>(formatter)
    }
}
