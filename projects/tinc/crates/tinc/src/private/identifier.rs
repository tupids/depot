use std::borrow::Cow;
use std::marker::PhantomData;
use std::str::FromStr;

/// The field names of a message or the variant names of a oneof.
pub trait Identifier: FromStr + Copy + Eq + Ord + std::hash::Hash {
    const OPTIONS: &'static [&'static str];

    fn name(&self) -> &'static str;
}

pub trait IdentifierFor {
    const NAME: &'static str;

    type Identifier: Identifier;
}

impl<T: IdentifierFor> IdentifierFor for Option<T> {
    type Identifier = T::Identifier;

    const NAME: &'static str = T::NAME;
}

impl<T: IdentifierFor> IdentifierFor for Box<T> {
    type Identifier = T::Identifier;

    const NAME: &'static str = T::NAME;
}

pub enum IdentifiedValue<'a, F> {
    Found(F),
    Unknown(Cow<'a, str>),
}

/// Reads a key as an `F`, keeping unknown keys for the error path.
pub struct IdentifierDeserializer<F>(PhantomData<F>);

impl<F> IdentifierDeserializer<F> {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<'de, F: Identifier> serde::de::Visitor<'de> for IdentifierDeserializer<F> {
    type Value = IdentifiedValue<'de, F>;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "a field name")
    }

    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(F::from_str(v).map_or_else(
            |_| IdentifiedValue::Unknown(Cow::Owned(v.to_owned())),
            IdentifiedValue::Found,
        ))
    }

    fn visit_borrowed_str<E: serde::de::Error>(self, v: &'de str) -> Result<Self::Value, E> {
        Ok(F::from_str(v).map_or_else(
            |_| IdentifiedValue::Unknown(Cow::Borrowed(v)),
            IdentifiedValue::Found,
        ))
    }
}

impl<'de, F: Identifier> serde::de::DeserializeSeed<'de> for IdentifierDeserializer<F> {
    type Value = IdentifiedValue<'de, F>;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_identifier(self)
    }
}
