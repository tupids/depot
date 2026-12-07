//! JSON forms of the protobuf well-known types, following the proto3 JSON mapping.

use std::collections::BTreeMap;
use std::fmt;

use prost_types::value::Kind;
use serde::de::{self, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::ser::{Error as _, Serializer};
use tinc_cel::{CelString, CelValue, NumberTy};

use super::{Expected, Leaf, LeafTracker, SerializeAs, TrackerFor, Via, WellKnown};

/// Leaf, tracker and expectation impls for one well-known type, read with `$visitor`.
macro_rules! well_known_leaf {
    ($($ty:ty => $name:literal, $read:ident($visitor:expr)),* $(,)?) => {$(
        impl Leaf for $ty {
            type Target = $ty;

            fn read<'de, D: de::Deserializer<'de>>(target: &mut $ty, de: D) -> Result<(), D::Error> {
                *target = de.$read($visitor)?;
                Ok(())
            }
        }

        impl TrackerFor for $ty {
            type Tracker = LeafTracker<$ty>;
        }

        impl Expected for $ty {
            fn expecting(formatter: &mut fmt::Formatter) -> fmt::Result {
                write!(formatter, $name)
            }
        }
    )*};
}

well_known_leaf!(
    prost_types::Struct => "struct", deserialize_map(StructVisitor),
    prost_types::ListValue => "list", deserialize_any(ListVisitor),
    prost_types::Value => "value", deserialize_any(ValueVisitor),
    prost_types::Timestamp => "timestamp", deserialize_str(TimestampVisitor),
    prost_types::Duration => "duration", deserialize_str(DurationVisitor),
    () => "empty object", deserialize_any(EmptyVisitor),
);

/// A leaf read on its own, for path parameters.
pub struct LeafValue<T: Leaf>(pub T::Target);

impl<'de, T: Leaf> de::Deserialize<'de> for LeafValue<T> {
    fn deserialize<D: de::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        let mut value = T::Target::default();

        T::read(&mut value, de)?;
        Ok(Self(value))
    }
}

struct StructVisitor;

impl<'de> Visitor<'de> for StructVisitor {
    type Value = prost_types::Struct;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a struct")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut fields = BTreeMap::new();

        while let Some((key, AnyValue(value))) = map.next_entry::<String, AnyValue>()? {
            fields.insert(key, value);
        }

        Ok(prost_types::Struct { fields })
    }
}

struct ListVisitor;

impl<'de> Visitor<'de> for ListVisitor {
    type Value = prost_types::ListValue;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a list")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut values = Vec::new();

        while let Some(AnyValue(value)) = seq.next_element()? {
            values.push(value);
        }

        Ok(prost_types::ListValue { values })
    }
}

struct AnyValue(prost_types::Value);

impl<'de> de::Deserialize<'de> for AnyValue {
    fn deserialize<D: de::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        de.deserialize_any(ValueVisitor).map(AnyValue)
    }
}

struct ValueVisitor;

fn value(kind: Kind) -> prost_types::Value {
    prost_types::Value { kind: Some(kind) }
}

macro_rules! visit_number {
    ($($visit:ident($ty:ty)),*) => {$(
        fn $visit<E: de::Error>(self, v: $ty) -> Result<Self::Value, E> {
            Ok(value(Kind::NumberValue(v as f64)))
        }
    )*};
}

impl<'de> Visitor<'de> for ValueVisitor {
    type Value = prost_types::Value;

    visit_number!(
        visit_f32(f32),
        visit_f64(f64),
        visit_i8(i8),
        visit_i16(i16),
        visit_i32(i32),
        visit_i64(i64),
        visit_u8(u8),
        visit_u16(u16),
        visit_u32(u32),
        visit_u64(u64)
    );

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a value")
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
        Ok(value(Kind::BoolValue(v)))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        self.visit_string(v.to_owned())
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
        Ok(value(Kind::StringValue(v)))
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        StructVisitor
            .visit_map(map)
            .map(|s| value(Kind::StructValue(s)))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
        ListVisitor
            .visit_seq(seq)
            .map(|l| value(Kind::ListValue(l)))
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(value(Kind::NullValue(
            prost_types::NullValue::NullValue as i32,
        )))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        self.visit_none()
    }

    fn visit_some<D: de::Deserializer<'de>>(self, de: D) -> Result<Self::Value, D::Error> {
        de.deserialize_any(self)
    }

    fn visit_newtype_struct<D: de::Deserializer<'de>>(
        self,
        de: D,
    ) -> Result<Self::Value, D::Error> {
        de.deserialize_any(self)
    }
}

struct TimestampVisitor;

impl Visitor<'_> for TimestampVisitor {
    type Value = prost_types::Timestamp;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a timestamp")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        let timestamp = chrono::DateTime::parse_from_rfc3339(v).map_err(E::custom)?;

        Ok(prost_types::Timestamp {
            seconds: timestamp.timestamp(),
            nanos: timestamp.timestamp_subsec_nanos() as i32,
        })
    }
}

struct DurationVisitor;

impl Visitor<'_> for DurationVisitor {
    type Value = prost_types::Duration;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a duration")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        parse_duration(v).ok_or_else(|| E::custom("invalid duration format"))
    }
}

/// Parses `[-+]seconds[.fraction]s`. Digits past nanosecond precision are dropped.
fn parse_duration(v: &str) -> Option<prost_types::Duration> {
    // ASCII only, so the byte slicing below stays on character boundaries.
    let v = v.strip_suffix('s').filter(|v| v.is_ascii())?;
    let (sign, v) = match v.as_bytes().first()? {
        b'-' => (-1, &v[1..]),
        b'+' => (1, &v[1..]),
        _ => (1, v),
    };

    let (seconds, fraction) = v.split_once('.').unwrap_or((v, "0"));
    let starts_with_digit = |s: &str| s.as_bytes().first().is_some_and(u8::is_ascii_digit);

    if !starts_with_digit(seconds) || !starts_with_digit(fraction) {
        return None;
    }

    let fraction = &fraction[..fraction.len().min(9)];
    let nanos = fraction.parse::<i32>().ok()? * 10_i32.pow(9 - fraction.len() as u32);

    Some(prost_types::Duration {
        seconds: seconds.parse::<i64>().ok()? * sign as i64,
        nanos: nanos * sign,
    })
}

struct EmptyVisitor;

impl<'de> Visitor<'de> for EmptyVisitor {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("an empty value")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        match seq.next_element::<IgnoredAny>()? {
            Some(_) => Err(de::Error::custom("expected empty sequence")),
            None => Ok(()),
        }
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        match map.next_key::<IgnoredAny>()? {
            Some(_) => Err(de::Error::custom("expected empty map")),
            None => Ok(()),
        }
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<(), E> {
        if v.is_empty() {
            Ok(())
        } else {
            Err(E::custom("expected empty string"))
        }
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<(), E> {
        if v.is_empty() {
            Ok(())
        } else {
            Err(E::custom("expected empty bytes"))
        }
    }

    fn visit_some<D: de::Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
        de.deserialize_any(self)
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_none<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }
}

impl SerializeAs<WellKnown> for prost_types::Struct {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(
            self.fields
                .iter()
                .map(|(key, value)| (key, Via::<WellKnown, _>::new(value))),
        )
    }
}

impl SerializeAs<WellKnown> for prost_types::ListValue {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.values.iter().map(Via::<WellKnown, _>::new))
    }
}

impl SerializeAs<WellKnown> for prost_types::Value {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.kind {
            None | Some(Kind::NullValue(_)) => serializer.serialize_none(),
            Some(Kind::NumberValue(value)) => serializer.serialize_f64(*value),
            Some(Kind::StringValue(value)) => serializer.serialize_str(value),
            Some(Kind::BoolValue(value)) => serializer.serialize_bool(*value),
            Some(Kind::StructValue(value)) => value.serialize_as(serializer),
            Some(Kind::ListValue(value)) => value.serialize_as(serializer),
        }
    }
}

impl SerializeAs<WellKnown> for prost_types::Timestamp {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let timestamp = chrono::DateTime::from_timestamp(self.seconds, self.nanos as u32)
            .ok_or_else(|| S::Error::custom("timestamp out of range"))?;
        serializer.serialize_str(&timestamp.to_rfc3339())
    }
}

impl SerializeAs<WellKnown> for prost_types::Duration {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let sign = if self.seconds < 0 || self.nanos < 0 {
            "-"
        } else {
            ""
        };

        let mut s = format!("{sign}{}", self.seconds.unsigned_abs());

        if self.nanos != 0 {
            let fraction = format!("{:09}", self.nanos.unsigned_abs());

            s.push('.');
            s.push_str(fraction.trim_end_matches('0'));
        }

        s.push('s');
        serializer.serialize_str(&s)
    }
}

impl SerializeAs<WellKnown> for () {
    fn serialize_as<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(std::iter::empty::<((), ())>())
    }
}

/// The CEL value of a well-known type, for CEL expressions on fields of that type.
pub trait WellKnownToCel {
    fn to_cel(&self) -> CelValue<'_>;
}

impl WellKnownToCel for prost_types::Timestamp {
    fn to_cel(&self) -> CelValue<'_> {
        chrono::DateTime::from_timestamp(self.seconds, self.nanos as u32)
            .map_or(CelValue::Null, |ts| CelValue::Timestamp(ts.fixed_offset()))
    }
}

impl WellKnownToCel for prost_types::Duration {
    fn to_cel(&self) -> CelValue<'_> {
        // A client can send seconds beyond chrono's range, which the panicking constructors reject.
        chrono::Duration::try_seconds(self.seconds)
            .and_then(|seconds| {
                seconds.checked_add(&chrono::Duration::nanoseconds(self.nanos.into()))
            })
            .map_or(CelValue::Null, CelValue::Duration)
    }
}

impl WellKnownToCel for prost_types::Value {
    fn to_cel(&self) -> CelValue<'_> {
        match &self.kind {
            None | Some(Kind::NullValue(_)) => CelValue::Null,
            Some(Kind::NumberValue(value)) => CelValue::Number(NumberTy::F64(*value)),
            Some(Kind::StringValue(value)) => CelValue::String(CelString::Borrowed(value)),
            Some(Kind::BoolValue(value)) => CelValue::Bool(*value),
            Some(Kind::StructValue(value)) => value.to_cel(),
            Some(Kind::ListValue(value)) => value.to_cel(),
        }
    }
}

impl WellKnownToCel for prost_types::Struct {
    fn to_cel(&self) -> CelValue<'_> {
        CelValue::Map(
            self.fields
                .iter()
                .map(|(key, value)| (CelValue::String(CelString::Borrowed(key)), value.to_cel()))
                .collect(),
        )
    }
}

impl WellKnownToCel for prost_types::ListValue {
    fn to_cel(&self) -> CelValue<'_> {
        CelValue::List(self.values.iter().map(WellKnownToCel::to_cel).collect())
    }
}

impl WellKnownToCel for () {
    fn to_cel(&self) -> CelValue<'_> {
        CelValue::Null
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn duration(seconds: i64, nanos: i32) -> prost_types::Duration {
        prost_types::Duration { seconds, nanos }
    }

    #[test]
    fn duration_round_trip() {
        let cases = [
            ("1s", duration(1, 0)),
            ("-1s", duration(-1, 0)),
            ("0s", duration(0, 0)),
            ("0.5s", duration(0, 500_000_000)),
            ("-0.5s", duration(0, -500_000_000)),
            ("1.5s", duration(1, 500_000_000)),
            ("-1.5s", duration(-1, -500_000_000)),
            ("0.000000001s", duration(0, 1)),
            ("0.000000123s", duration(0, 123)),
            ("0.999999999s", duration(0, 999_999_999)),
            ("1.000000001s", duration(1, 1)),
            ("9223372036854775807s", duration(i64::MAX, 0)),
            ("-9223372036854775807s", duration(-i64::MAX, 0)),
        ];

        for (input, expected) in cases {
            assert_eq!(parse_duration(input), Some(expected), "{input}");
            let serialized = serde_json::to_value(Via::<WellKnown, _>::new(&expected)).unwrap();

            assert_eq!(serialized, input, "{input}");
        }

        for (input, expected) in [
            ("-0s", duration(0, 0)),
            ("+1s", duration(1, 0)),
            ("1.10s", duration(1, 100_000_000)),
            ("1.23456789055s", duration(1, 234_567_890)),
        ] {
            assert_eq!(parse_duration(input), Some(expected), "{input}");
        }
    }

    #[test]
    fn duration_rejects() {
        let invalid = [
            "",
            "abc",
            "1second",
            "s1",
            "1.23",
            "1 s",
            "s",
            "1.s",
            "1..0s",
            ".1s",
            "-.1s",
            "1.0.0s",
            "--1s",
            "-s",
            "1",
            "-1.",
            "1sabc",
            "1s1s",
            "1.0ss",
            "9223372036854775808s",
            "-9223372036854775809s",
            "1a.0s",
            "1.0as",
            "1a0s",
            " 1s",
            "1s ",
            "- 1s",
            "1.+0s",
            "-+1s",
            "+-1s",
            "1.é234567891s",
        ];
        for input in invalid {
            assert_eq!(parse_duration(input), None, "{input}");
        }

        let error = DurationVisitor
            .visit_str::<de::value::Error>("x")
            .unwrap_err();
        assert_eq!(error.to_string(), "invalid duration format");
    }

    #[test]
    fn timestamp_serializes_far_future() {
        let timestamp = prost_types::Timestamp {
            seconds: 253_402_300_799,
            nanos: 0,
        };

        let serialized = serde_json::to_value(Via::<WellKnown, _>::new(&timestamp)).unwrap();

        assert_eq!(serialized, "9999-12-31T23:59:59+00:00");
    }
}
