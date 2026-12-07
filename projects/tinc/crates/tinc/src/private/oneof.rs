use serde::de::{DeserializeSeed, IgnoredAny, Unexpected, VariantAccess};

use super::{
    DeserializeContent, DeserializeHelper, Expected, IdentifiedValue, Identifier,
    IdentifierDeserializer, IdentifierFor, MapAccessValueDeserializer, SerdeDeserializer,
    SerdePathToken, StructTracker, TrackedError, TrackedStructDeserializer, Tracker, TrackerFor,
    TrackerWrapper, report_de_error, report_tracked_error, set_irrecoverable,
};

/// The oneof enum inside a oneof field's `Option`, for the tracker derive.
pub trait OneOfHelper {
    type Target;
}

impl<T> OneOfHelper for Option<T> {
    type Target = T;
}

/// The two keys of a tagged oneof: the variant name and its content.
pub trait TaggedOneOfIdentifier: Identifier {
    const TAG: Self;
    const CONTENT: Self;
}

/// Reads the field or variant `identifier` into `value`.
pub trait TrackerDeserializeIdentifier<'de>: Tracker
where
    Self::Target: IdentifierFor,
{
    fn deserialize<D: DeserializeContent<'de>>(
        &mut self,
        value: &mut Self::Target,
        identifier: <Self::Target as IdentifierFor>::Identifier,
        deserializer: D,
    ) -> Result<(), D::Error>;
}

pub trait TrackedOneOfVariant {
    type Variant: Identifier;
}

pub trait TrackedOneOfDeserializer<'de>:
    TrackerFor + IdentifierFor + TrackedOneOfVariant + Sized
where
    Self::Tracker: TrackerWrapper,
{
    const DENY_UNKNOWN_FIELDS: bool = false;

    fn deserialize<D: DeserializeContent<'de>>(
        value: &mut Option<Self>,
        identifier: Self::Variant,
        tracker: &mut Option<<Self::Tracker as TrackerWrapper>::Tracker>,
        deserializer: D,
    ) -> Result<(), D::Error>;

    fn tracker_to_identifier(tracker: &<Self::Tracker as TrackerWrapper>::Tracker)
    -> Self::Variant;
    fn value_to_identifier(value: &Self) -> Self::Variant;
}

/// Tracks an externally tagged oneof: `{"variant": content}`.
#[derive(Debug)]
pub struct OneOfTracker<T>(pub Option<T>);

impl<T> Default for OneOfTracker<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> std::ops::Deref for OneOfTracker<T> {
    type Target = Option<T>;

    fn deref(&self) -> &Option<T> {
        &self.0
    }
}

impl<T> std::ops::DerefMut for OneOfTracker<T> {
    fn deref_mut(&mut self) -> &mut Option<T> {
        &mut self.0
    }
}

impl<T: Tracker> TrackerWrapper for OneOfTracker<T> {
    type Tracker = T;
}

impl<T: Tracker> Tracker for OneOfTracker<T> {
    type Target = Option<T::Target>;

    fn allow_duplicates(&self) -> bool {
        self.0.as_ref().is_none_or(Tracker::allow_duplicates)
    }
}

impl<'de, T> DeserializeSeed<'de> for DeserializeHelper<'_, OneOfTracker<T>>
where
    T: Tracker,
    T::Target: TrackedOneOfDeserializer<
            'de,
            Tracker = OneOfTracker<T>,
            Variant = <T::Target as IdentifierFor>::Identifier,
        >,
{
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_enum(
            T::Target::NAME,
            <T::Target as IdentifierFor>::Identifier::OPTIONS,
            self,
        )
    }
}

impl<'de, T> serde::de::Visitor<'de> for DeserializeHelper<'_, OneOfTracker<T>>
where
    T: Tracker,
    T::Target: TrackedOneOfDeserializer<
            'de,
            Tracker = OneOfTracker<T>,
            Variant = <T::Target as IdentifierFor>::Identifier,
        >,
{
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "one of")
    }

    fn visit_enum<A: serde::de::EnumAccess<'de>>(self, data: A) -> Result<(), A::Error> {
        let identifier = IdentifierDeserializer::<<T::Target as IdentifierFor>::Identifier>::new();
        let (variant, access) = data.variant_seed(identifier)?;

        match variant {
            IdentifiedValue::Found(variant) => {
                let _token = SerdePathToken::push_field(variant.name());

                T::Target::deserialize(self.value, variant, self.tracker, VariantContent(access))
            }
            IdentifiedValue::Unknown(variant) => {
                report_de_error(<A::Error as serde::de::Error>::unknown_variant(
                    &variant,
                    <T::Target as IdentifierFor>::Identifier::OPTIONS,
                ))?;
                access
                    .newtype_variant::<IgnoredAny>()
                    .inspect_err(|_| set_irrecoverable())?;
                Ok(())
            }
        }
    }
}

struct VariantContent<A>(A);

impl<'de, A: VariantAccess<'de>> DeserializeContent<'de> for VariantContent<A> {
    type Error = A::Error;

    fn deserialize_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, A::Error> {
        self.0.newtype_variant_seed(seed)
    }
}

/// Tracks an adjacently tagged oneof: `{"tag": "variant", "content": ...}`. The content may come
/// before the tag, so it is buffered until the tag is known.
pub struct TaggedOneOfTracker<T: Tracker>
where
    T::Target: TrackedOneOfVariant,
{
    tracker: Option<T>,
    tag_invalid: bool,
    tag: Option<<T::Target as TrackedOneOfVariant>::Variant>,
    content_buffer: Vec<serde_json::Value>,
}

impl<T: Tracker> Default for TaggedOneOfTracker<T>
where
    T::Target: TrackedOneOfVariant,
{
    fn default() -> Self {
        Self {
            tracker: None,
            tag_invalid: false,
            tag: None,
            content_buffer: Vec::new(),
        }
    }
}

impl<T: Tracker + std::fmt::Debug> std::fmt::Debug for TaggedOneOfTracker<T>
where
    T::Target: TrackedOneOfVariant,
{
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("TaggedOneOfTracker")
            .field("tracker", &self.tracker)
            .field("tag_invalid", &self.tag_invalid)
            .field("tag", &self.tag.map(|t| t.name()))
            .field("content_buffer", &self.content_buffer)
            .finish()
    }
}

impl<T: Tracker> std::ops::Deref for TaggedOneOfTracker<T>
where
    T::Target: TrackedOneOfVariant,
{
    type Target = Option<T>;

    fn deref(&self) -> &Option<T> {
        &self.tracker
    }
}

impl<T: Tracker> std::ops::DerefMut for TaggedOneOfTracker<T>
where
    T::Target: TrackedOneOfVariant,
{
    fn deref_mut(&mut self) -> &mut Option<T> {
        &mut self.tracker
    }
}

impl<T: Tracker> TrackerWrapper for TaggedOneOfTracker<T>
where
    T::Target: TrackedOneOfVariant,
{
    type Tracker = T;
}

impl<T: Tracker> Tracker for TaggedOneOfTracker<T>
where
    T::Target: TrackedOneOfVariant,
{
    type Target = Option<T::Target>;

    fn allow_duplicates(&self) -> bool {
        self.tracker.as_ref().is_none_or(Tracker::allow_duplicates)
    }
}

impl<'de, T> DeserializeSeed<'de> for DeserializeHelper<'_, TaggedOneOfTracker<T>>
where
    T: Tracker,
    T::Target: TrackedOneOfDeserializer<'de, Tracker = TaggedOneOfTracker<T>>,
    <T::Target as IdentifierFor>::Identifier: TaggedOneOfIdentifier,
{
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_struct(
            T::Target::NAME,
            <T::Target as IdentifierFor>::Identifier::OPTIONS,
            self,
        )
    }
}

impl<'de, T> serde::de::Visitor<'de> for DeserializeHelper<'_, TaggedOneOfTracker<T>>
where
    T: Tracker,
    T::Target: TrackedOneOfDeserializer<'de, Tracker = TaggedOneOfTracker<T>>,
    <T::Target as IdentifierFor>::Identifier: TaggedOneOfIdentifier,
{
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        <T::Target as Expected>::expecting(formatter)
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map
            .next_key_seed(IdentifierDeserializer::<
                <T::Target as IdentifierFor>::Identifier,
            >::new())
            .inspect_err(|_| set_irrecoverable())?
        {
            let _token = SerdePathToken::push_field(match &key {
                IdentifiedValue::Found(tag) => tag.name(),
                IdentifiedValue::Unknown(v) => v,
            });

            let mut deserialized = false;

            match key {
                IdentifiedValue::Found(key) => {
                    let content = MapAccessValueDeserializer {
                        map: &mut map,
                        deserialized: &mut deserialized,
                    };

                    self.tracker.deserialize_key(self.value, key, content)?;
                }
                IdentifiedValue::Unknown(_) => {
                    report_tracked_error(TrackedError::unknown_field(
                        T::Target::DENY_UNKNOWN_FIELDS,
                    ))?;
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

impl<T: Tracker> TaggedOneOfTracker<T>
where
    T::Target: TrackedOneOfVariant,
{
    fn deserialize_key<'de, D: DeserializeContent<'de>>(
        &mut self,
        value: &mut Option<T::Target>,
        key: <T::Target as IdentifierFor>::Identifier,
        deserializer: D,
    ) -> Result<(), D::Error>
    where
        T::Target: TrackedOneOfDeserializer<'de, Tracker = Self>,
        <T::Target as IdentifierFor>::Identifier: TaggedOneOfIdentifier,
    {
        type Id<T> = <<T as Tracker>::Target as IdentifierFor>::Identifier;

        if key == Id::<T>::TAG {
            let tag = deserializer.deserialize_seed(IdentifierDeserializer::<
                <T::Target as TrackedOneOfVariant>::Variant,
            >::new())?;
            match (tag, self.tag) {
                (IdentifiedValue::Found(tag), existing) if !self.tag_invalid => {
                    match existing {
                        Some(existing) if existing != tag => {
                            report_de_error(<D::Error as serde::de::Error>::invalid_value(
                                Unexpected::Str(tag.name()),
                                &existing.name(),
                            ))?
                        }
                        Some(_) => {}
                        None => self.tag = Some(tag),
                    }

                    let _token = SerdePathToken::replace_field(Id::<T>::CONTENT.name());

                    for content in self.content_buffer.drain(..) {
                        let content = SerdeDeserializer(
                            serde::de::IntoDeserializer::into_deserializer(content),
                        );
                        let result: Result<(), serde_json::Error> =
                            T::Target::deserialize(value, tag, &mut self.tracker, content);
                        if let Err(error) = result {
                            report_de_error(<D::Error as serde::de::Error>::custom(error))?;
                        }
                    }
                }
                (IdentifiedValue::Unknown(v), existing) => {
                    self.tag_invalid = true;
                    let error = match existing {
                        Some(tag) => <D::Error as serde::de::Error>::invalid_value(
                            Unexpected::Str(&v),
                            &tag.name(),
                        ),
                        None => <D::Error as serde::de::Error>::unknown_variant(
                            &v,
                            <T::Target as TrackedOneOfVariant>::Variant::OPTIONS,
                        ),
                    };

                    report_de_error(error)?;
                }
                _ => {}
            }
        } else if key == Id::<T>::CONTENT {
            if self.tag_invalid {
                return Ok(());
            }

            match self.tag {
                Some(tag) => {
                    if let Err(error) =
                        T::Target::deserialize(value, tag, &mut self.tracker, deserializer)
                    {
                        report_de_error(error)?;
                    }
                }
                None => {
                    let content = deserializer
                        .deserialize::<serde_json::Value>()
                        .inspect_err(|_| set_irrecoverable())?;
                    self.content_buffer.push(content);
                }
            }
        } else {
            report_tracked_error(TrackedError::unknown_field(T::Target::DENY_UNKNOWN_FIELDS))?;
        }

        Ok(())
    }
}

impl<'de, T> TrackerDeserializeIdentifier<'de> for OneOfTracker<T>
where
    T: Tracker,
    T::Target: TrackedOneOfDeserializer<
            'de,
            Tracker = OneOfTracker<T>,
            Variant = <T::Target as IdentifierFor>::Identifier,
        >,
{
    fn deserialize<D: DeserializeContent<'de>>(
        &mut self,
        value: &mut Self::Target,
        identifier: <T::Target as IdentifierFor>::Identifier,
        deserializer: D,
    ) -> Result<(), D::Error> {
        T::Target::deserialize(value, identifier, self, deserializer)
    }
}

impl<'de, T> TrackerDeserializeIdentifier<'de> for TaggedOneOfTracker<T>
where
    T: Tracker,
    T::Target: TrackedOneOfDeserializer<'de, Tracker = TaggedOneOfTracker<T>>,
    <T::Target as IdentifierFor>::Identifier: TaggedOneOfIdentifier,
{
    fn deserialize<D: DeserializeContent<'de>>(
        &mut self,
        value: &mut Self::Target,
        identifier: <T::Target as IdentifierFor>::Identifier,
        deserializer: D,
    ) -> Result<(), D::Error> {
        self.deserialize_key(value, identifier, deserializer)
    }
}

impl<'de, T> TrackerDeserializeIdentifier<'de> for StructTracker<T>
where
    T: Tracker,
    T::Target: IdentifierFor + TrackedStructDeserializer<'de, Tracker = Self>,
{
    fn deserialize<D: DeserializeContent<'de>>(
        &mut self,
        value: &mut Self::Target,
        identifier: <T::Target as IdentifierFor>::Identifier,
        deserializer: D,
    ) -> Result<(), D::Error> {
        T::Target::deserialize(value, identifier, self, deserializer)
    }
}
