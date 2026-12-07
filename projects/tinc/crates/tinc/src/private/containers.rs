//! Trackers for optional values, lists, maps and messages. `Option<T>` and `Vec<T>` are the
//! trackers of optional and repeated fields.

use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hash};
use std::marker::PhantomData;

use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};

use super::{
    DeserializeContent, DeserializeHelper, Expected, IdentifiedValue, Identifier,
    IdentifierDeserializer, IdentifierFor, MapAccessValueDeserializer, SerdePathToken,
    TrackedError, Tracker, TrackerFor, TrackerWrapper, report_de_error, report_tracked_error,
    set_irrecoverable,
};

impl<T: Tracker> Tracker for Option<T> {
    type Target = Option<T::Target>;

    fn allow_duplicates(&self) -> bool {
        self.as_ref().is_some_and(Tracker::allow_duplicates)
    }
}

impl<T: TrackerFor> TrackerFor for Option<T> {
    type Tracker = Option<T::Tracker>;
}

impl<'de, T: Tracker + Default> DeserializeSeed<'de> for DeserializeHelper<'_, Option<T>>
where
    T::Target: Default,
    for<'a> DeserializeHelper<'a, T>: DeserializeSeed<'de, Value = ()>,
{
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
        match self.value {
            // A value already set by an earlier key keeps merging.
            Some(value) => DeserializeHelper {
                value,
                tracker: self.tracker.get_or_insert_default(),
            }
            .deserialize(de),
            None => de.deserialize_option(self),
        }
    }
}

impl<'de, T: Tracker + Default> Visitor<'de> for DeserializeHelper<'_, Option<T>>
where
    T::Target: Default,
    for<'a> DeserializeHelper<'a, T>: DeserializeSeed<'de, Value = ()>,
{
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        Option::<T::Target>::expecting(formatter)
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_some<D: serde::Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
        DeserializeHelper {
            value: self.value.get_or_insert_default(),
            tracker: self.tracker.get_or_insert_default(),
        }
        .deserialize(de)
    }
}

impl<T: Tracker> Tracker for Vec<T> {
    type Target = Vec<T::Target>;

    fn allow_duplicates(&self) -> bool {
        false
    }
}

impl<T: TrackerFor> TrackerFor for Vec<T> {
    type Tracker = Vec<T::Tracker>;
}

impl<'de, T: Tracker + Default> DeserializeSeed<'de> for DeserializeHelper<'_, Vec<T>>
where
    T::Target: Default,
    for<'a> DeserializeHelper<'a, T>: DeserializeSeed<'de, Value = ()>,
{
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
        de.deserialize_seq(self)
    }
}

impl<'de, T: Tracker + Default> Visitor<'de> for DeserializeHelper<'_, Vec<T>>
where
    T::Target: Default,
    for<'a> DeserializeHelper<'a, T>: DeserializeSeed<'de, Value = ()>,
{
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        Vec::<T::Target>::expecting(formatter)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        if let Some(size) = seq.size_hint() {
            self.tracker.reserve(size);
            self.value.reserve(size);
        }

        for index in 0.. {
            let _token = SerdePathToken::push_index(index);
            let mut value = T::Target::default();
            let mut tracker = T::default();
            let helper = DeserializeHelper {
                value: &mut value,
                tracker: &mut tracker,
            };

            match seq.next_element_seed(helper) {
                Ok(Some(())) => {}
                Ok(None) => break,
                Err(error) => {
                    report_de_error(error)?;
                    break;
                }
            }

            self.value.push(value);
            self.tracker.push(tracker);
        }

        Ok(())
    }
}

/// Tracks each entry of a map `M` with values tracked by `T`.
pub struct MapTracker<K: Eq, T, M> {
    map: linear_map::LinearMap<K, T>,
    _marker: PhantomData<M>,
}

impl<K: Eq, T, M> std::ops::Deref for MapTracker<K, T, M> {
    type Target = linear_map::LinearMap<K, T>;

    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl<K: Eq + std::fmt::Debug, T: std::fmt::Debug, M> std::fmt::Debug for MapTracker<K, T, M> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.map.iter()).finish()
    }
}

impl<K: Eq, T, M> Default for MapTracker<K, T, M> {
    fn default() -> Self {
        Self {
            map: linear_map::LinearMap::new(),
            _marker: PhantomData,
        }
    }
}

impl<K: Eq, T: Tracker, M: Default + Expected> Tracker for MapTracker<K, T, M> {
    type Target = M;

    fn allow_duplicates(&self) -> bool {
        true
    }
}

impl<K: Hash + Eq + Expected, V: TrackerFor, S: Default> TrackerFor for HashMap<K, V, S> {
    type Tracker = MapTracker<K, V::Tracker, HashMap<K, <V::Tracker as Tracker>::Target, S>>;
}

impl<K: Ord + Expected, V: TrackerFor> TrackerFor for BTreeMap<K, V> {
    type Tracker = MapTracker<K, V::Tracker, BTreeMap<K, <V::Tracker as Tracker>::Target>>;
}

/// A `HashMap` or `BTreeMap` target.
pub(crate) trait Map<K, V> {
    fn get_mut(&mut self, key: &K) -> Option<&mut V>;
    fn insert(&mut self, key: K, value: V);
}

impl<K: Hash + Eq, V, S: BuildHasher> Map<K, V> for HashMap<K, V, S> {
    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        HashMap::get_mut(self, key)
    }

    fn insert(&mut self, key: K, value: V) {
        HashMap::insert(self, key, value);
    }
}

impl<K: Ord, V> Map<K, V> for BTreeMap<K, V> {
    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        BTreeMap::get_mut(self, key)
    }

    fn insert(&mut self, key: K, value: V) {
        BTreeMap::insert(self, key, value);
    }
}

impl<'de, K, T, M> DeserializeSeed<'de> for DeserializeHelper<'_, MapTracker<K, T, M>>
where
    T: Tracker + Default,
    T::Target: Default,
    for<'a> DeserializeHelper<'a, T>: DeserializeSeed<'de, Value = ()>,
    K: serde::Deserialize<'de> + Eq + Clone + std::fmt::Debug + Expected,
    M: Map<K, T::Target> + Default + Expected,
{
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
        de.deserialize_map(self)
    }
}

impl<'de, K, T, M> Visitor<'de> for DeserializeHelper<'_, MapTracker<K, T, M>>
where
    T: Tracker + Default,
    T::Target: Default,
    for<'a> DeserializeHelper<'a, T>: DeserializeSeed<'de, Value = ()>,
    K: serde::Deserialize<'de> + Eq + Clone + std::fmt::Debug + Expected,
    M: Map<K, T::Target> + Default + Expected,
{
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        M::expecting(formatter)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<K>().inspect_err(|_| set_irrecoverable())? {
            let _token = SerdePathToken::push_key(&key);
            let entry = self.tracker.map.entry(key.clone());

            if let linear_map::Entry::Occupied(entry) = &entry
                && !entry.get().allow_duplicates()
            {
                report_tracked_error(TrackedError::duplicate_field())?;
                map.next_value::<IgnoredAny>()
                    .inspect_err(|_| set_irrecoverable())?;
                continue;
            }

            let tracker = entry.or_insert_with(Default::default);
            let mut new_value = None;
            let value = match self.value.get_mut(&key) {
                Some(value) => value,
                None => new_value.insert(T::Target::default()),
            };

            if let Err(error) = map.next_value_seed(DeserializeHelper { value, tracker }) {
                report_de_error(error)?;
                continue;
            }

            drop(_token);
            if let Some(value) = new_value {
                self.value.insert(key, value);
            }
        }

        Ok(())
    }
}

/// Reads one field of a message, called with each key of the input.
pub trait TrackedStructDeserializer<'de>: Sized + TrackerFor + IdentifierFor + Expected
where
    Self::Tracker: TrackerWrapper,
{
    const DENY_UNKNOWN_FIELDS: bool = false;

    fn deserialize<D: DeserializeContent<'de>>(
        &mut self,
        field: Self::Identifier,
        tracker: &mut <Self::Tracker as TrackerWrapper>::Tracker,
        deserializer: D,
    ) -> Result<(), D::Error>;
}

impl<'de, T> TrackedStructDeserializer<'de> for Box<T>
where
    T: TrackedStructDeserializer<'de> + Default,
    T::Tracker: Tracker<Target = T> + Default + TrackerWrapper,
{
    const DENY_UNKNOWN_FIELDS: bool = T::DENY_UNKNOWN_FIELDS;

    fn deserialize<D: DeserializeContent<'de>>(
        &mut self,
        field: Self::Identifier,
        tracker: &mut <Self::Tracker as TrackerWrapper>::Tracker,
        deserializer: D,
    ) -> Result<(), D::Error> {
        T::deserialize(self.as_mut(), field, tracker, deserializer)
    }
}

/// Wraps the tracker the derive generates for a message.
#[derive(Debug, Default)]
pub struct StructTracker<T>(pub T);

impl<T: Tracker> TrackerWrapper for StructTracker<T> {
    type Tracker = T;
}

impl<T> std::ops::Deref for StructTracker<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> std::ops::DerefMut for StructTracker<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T: Tracker> Tracker for StructTracker<T> {
    type Target = T::Target;

    fn allow_duplicates(&self) -> bool {
        self.0.allow_duplicates()
    }
}

impl<'de, T, S> DeserializeSeed<'de> for DeserializeHelper<'_, StructTracker<T>>
where
    T: Tracker<Target = S>,
    S: TrackedStructDeserializer<'de, Tracker = StructTracker<T>>,
{
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_struct(S::NAME, <S::Identifier as Identifier>::OPTIONS, self)
    }
}

impl<'de, T, S> Visitor<'de> for DeserializeHelper<'_, StructTracker<T>>
where
    T: Tracker<Target = S>,
    S: TrackedStructDeserializer<'de, Tracker = StructTracker<T>>,
{
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        S::expecting(formatter)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map
            .next_key_seed(IdentifierDeserializer::<S::Identifier>::new())
            .inspect_err(|_| set_irrecoverable())?
        {
            let mut deserialized = false;

            match key {
                IdentifiedValue::Found(field) => {
                    let _token = SerdePathToken::push_field(field.name());
                    let content = MapAccessValueDeserializer {
                        map: &mut map,
                        deserialized: &mut deserialized,
                    };

                    S::deserialize(self.value, field, self.tracker, content)?;
                }
                IdentifiedValue::Unknown(field) => {
                    let _token = SerdePathToken::push_field(&field);

                    report_tracked_error(TrackedError::unknown_field(S::DENY_UNKNOWN_FIELDS))?;
                }
            }

            if !deserialized {
                map.next_value::<IgnoredAny>()
                    .inspect_err(|_| set_irrecoverable())?;
            }
        }

        Ok(())
    }
}
