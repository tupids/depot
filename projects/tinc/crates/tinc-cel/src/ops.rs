use std::borrow::Cow;
use std::cmp::Ordering;
use std::sync::Arc;

use bytes::Bytes;
use num_traits::ToPrimitive;

use crate::{CelBytes, CelEnum, CelError, CelString, CelValue, CelValueConv, EnumVtable, NumberTy};

type Result<'a, T> = std::result::Result<T, CelError<'a>>;

fn number_op<'a>(
    left: CelValue<'a>,
    right: CelValue<'a>,
    op: &'static str,
    f: fn(NumberTy, NumberTy) -> Result<'static, NumberTy>,
) -> Result<'a, CelValue<'static>> {
    match (left, right) {
        (CelValue::Number(l), CelValue::Number(r)) => Ok(CelValue::Number(f(l, r)?)),
        (left, right) => Err(CelError::BadOperation { left, right, op }),
    }
}

fn compare<'a>(
    left: CelValue<'a>,
    right: CelValue<'a>,
    op: &'static str,
    f: fn(Ordering) -> bool,
) -> Result<'a, bool> {
    match left.partial_cmp(&right) {
        Some(ordering) => Ok(f(ordering)),
        None => Err(CelError::BadOperation { left, right, op }),
    }
}

/// Applies `f` to two strings or byte strings, which CEL treats alike.
fn bytes_op<'a>(
    left: CelValue<'a>,
    right: CelValue<'a>,
    op: &'static str,
    f: fn(&[u8], &[u8]) -> bool,
) -> Result<'a, bool> {
    if let (Some(l), Some(r)) = (left.as_bytes(), right.as_bytes()) {
        return Ok(f(l, r));
    }

    Err(CelError::BadOperation { left, right, op })
}

/// Checks a string, or bytes that are UTF-8. Bytes of length `raw_len` are the binary form of
/// the value (an IPv4 address is 4 bytes, a UUID 16) and pass as they are.
fn check_str<'a>(
    value: CelValue<'a>,
    op: &'static str,
    raw_len: Option<usize>,
    check: fn(&str) -> bool,
) -> Result<'a, bool> {
    match value {
        CelValue::String(s) => Ok(check(&s)),
        CelValue::Bytes(b) => {
            Ok(Some(b.as_ref().len()) == raw_len
                || std::str::from_utf8(b.as_ref()).is_ok_and(check))
        }
        value => Err(CelError::BadUnaryOperation { op, value }),
    }
}

fn check_float<'a>(
    value: CelValue<'a>,
    op: &'static str,
    check: fn(f64) -> bool,
) -> Result<'a, bool> {
    match value {
        CelValue::Number(NumberTy::F64(f)) => Ok(check(f)),
        CelValue::Number(_) => Ok(false),
        value => Err(CelError::BadUnaryOperation { op, value }),
    }
}

/// The items a comprehension walks: the elements of a list or the keys of a map.
fn items<'a>(value: CelValue<'a>, op: &'static str) -> Result<'a, Arc<[CelValue<'a>]>> {
    match value {
        CelValue::List(items) => Ok(items),
        CelValue::Map(map) => Ok(map.iter().map(|(key, _)| key.clone()).collect()),
        value => Err(CelError::BadUnaryOperation { op, value }),
    }
}

/// Converts a string or number to another number type, or to null when it does not fit.
fn to_number<'a>(
    value: CelValue<'a>,
    op: &'static str,
    parse: fn(&str) -> Option<NumberTy>,
    convert: fn(NumberTy) -> Option<NumberTy>,
) -> Result<'a, CelValue<'a>> {
    let number = match value {
        CelValue::String(s) => parse(&s),
        CelValue::Number(n) => convert(n),
        value => return Err(CelError::BadUnaryOperation { op, value }),
    };

    Ok(number.map_or(CelValue::Null, CelValue::Number))
}

impl<'a> CelValue<'a> {
    pub fn cel_access<'b>(
        container: impl CelValueConv<'a>,
        key: impl CelValueConv<'b>,
    ) -> Result<'b, CelValue<'a>>
    where
        'a: 'b,
    {
        let key = key.conv();

        match container.conv() {
            CelValue::Map(map) => map
                .iter()
                .find(|(k, _)| k == &key)
                .map(|(_, v)| v.clone())
                .ok_or(CelError::MapKeyNotFound(key)),
            CelValue::List(list) => match key.as_number().and_then(|n| n.to_usize()) {
                Some(idx) => list
                    .get(idx)
                    .cloned()
                    .ok_or(CelError::IndexOutOfBounds(idx, list.len())),
                None => Err(CelError::IndexWithBadIndex(key)),
            },
            container => Err(CelError::BadAccess {
                member: key,
                container,
            }),
        }
    }

    pub fn cel_add(
        left: impl CelValueConv<'a>,
        right: impl CelValueConv<'a>,
    ) -> Result<'a, CelValue<'a>> {
        match (left.conv(), right.conv()) {
            (CelValue::Number(l), CelValue::Number(r)) => Ok(CelValue::Number(l.cel_add(r)?)),
            (CelValue::String(l), CelValue::String(r)) => Ok(CelValue::String(CelString::Owned(
                format!("{}{}", l.as_ref(), r.as_ref()).into(),
            ))),
            (CelValue::Bytes(l), CelValue::Bytes(r)) => Ok(CelValue::Bytes(CelBytes::Owned(
                [l.as_ref(), r.as_ref()].concat().into(),
            ))),
            (CelValue::List(l), CelValue::List(r)) => {
                Ok(CelValue::List(l.iter().chain(r.iter()).cloned().collect()))
            }
            (CelValue::Map(l), CelValue::Map(r)) => {
                Ok(CelValue::Map(l.iter().chain(r.iter()).cloned().collect()))
            }
            (left, right) => Err(CelError::BadOperation {
                left,
                right,
                op: "+",
            }),
        }
    }

    pub fn cel_sub(
        left: impl CelValueConv<'a>,
        right: impl CelValueConv<'a>,
    ) -> Result<'a, CelValue<'static>> {
        number_op(left.conv(), right.conv(), "-", NumberTy::cel_sub)
    }

    pub fn cel_mul(
        left: impl CelValueConv<'a>,
        right: impl CelValueConv<'a>,
    ) -> Result<'a, CelValue<'static>> {
        number_op(left.conv(), right.conv(), "*", NumberTy::cel_mul)
    }

    pub fn cel_div(
        left: impl CelValueConv<'a>,
        right: impl CelValueConv<'a>,
    ) -> Result<'a, CelValue<'static>> {
        number_op(left.conv(), right.conv(), "/", NumberTy::cel_div)
    }

    pub fn cel_rem(
        left: impl CelValueConv<'a>,
        right: impl CelValueConv<'a>,
    ) -> Result<'a, CelValue<'static>> {
        number_op(left.conv(), right.conv(), "%", NumberTy::cel_rem)
    }

    pub fn cel_neg(input: impl CelValueConv<'a>) -> Result<'a, CelValue<'static>> {
        match input.conv() {
            CelValue::Number(n) => Ok(CelValue::Number(n.cel_neg()?)),
            value => Err(CelError::BadUnaryOperation { value, op: "-" }),
        }
    }

    pub fn cel_lt(left: impl CelValueConv<'a>, right: impl CelValueConv<'a>) -> Result<'a, bool> {
        compare(left.conv(), right.conv(), "<", Ordering::is_lt)
    }

    pub fn cel_lte(left: impl CelValueConv<'a>, right: impl CelValueConv<'a>) -> Result<'a, bool> {
        compare(left.conv(), right.conv(), "<=", Ordering::is_le)
    }

    pub fn cel_gt(left: impl CelValueConv<'a>, right: impl CelValueConv<'a>) -> Result<'a, bool> {
        compare(left.conv(), right.conv(), ">", Ordering::is_gt)
    }

    pub fn cel_gte(left: impl CelValueConv<'a>, right: impl CelValueConv<'a>) -> Result<'a, bool> {
        compare(left.conv(), right.conv(), ">=", Ordering::is_ge)
    }

    pub fn cel_eq(left: impl CelValueConv<'a>, right: impl CelValueConv<'a>) -> Result<'a, bool> {
        Ok(left.conv() == right.conv())
    }

    pub fn cel_neq(left: impl CelValueConv<'a>, right: impl CelValueConv<'a>) -> Result<'a, bool> {
        Ok(left.conv() != right.conv())
    }

    pub fn cel_contains(
        left: impl CelValueConv<'a>,
        right: impl CelValueConv<'a>,
    ) -> Result<'a, bool> {
        Self::cel_in(right, left).map_err(|err| match err {
            CelError::BadOperation { left, right, .. } => CelError::BadOperation {
                left: right,
                right: left,
                op: "contains",
            },
            err => err,
        })
    }

    pub fn cel_in(left: impl CelValueConv<'a>, right: impl CelValueConv<'a>) -> Result<'a, bool> {
        match (left.conv(), right.conv()) {
            (left, CelValue::List(r)) => Ok(r.contains(&left)),
            (left, CelValue::Map(r)) => Ok(r.iter().any(|(k, _)| k == &left)),
            (left, right) => bytes_op(left, right, "in", |needle, haystack| {
                needle.is_empty() || haystack.windows(needle.len()).any(|w| w == needle)
            }),
        }
    }

    pub fn cel_starts_with(
        left: impl CelValueConv<'a>,
        right: impl CelValueConv<'a>,
    ) -> Result<'a, bool> {
        bytes_op(left.conv(), right.conv(), "startsWith", <[u8]>::starts_with)
    }

    pub fn cel_ends_with(
        left: impl CelValueConv<'a>,
        right: impl CelValueConv<'a>,
    ) -> Result<'a, bool> {
        bytes_op(left.conv(), right.conv(), "endsWith", <[u8]>::ends_with)
    }

    pub fn cel_matches(value: impl CelValueConv<'a>, regex: &regex::Regex) -> Result<'a, bool> {
        match value.conv() {
            CelValue::String(s) => Ok(regex.is_match(&s)),
            CelValue::Bytes(b) => {
                Ok(std::str::from_utf8(b.as_ref()).is_ok_and(|s| regex.is_match(s)))
            }
            value => Err(CelError::BadUnaryOperation {
                op: "matches",
                value,
            }),
        }
    }

    pub fn cel_is_ipv4(value: impl CelValueConv<'a>) -> Result<'a, bool> {
        check_str(value.conv(), "isIpv4", Some(4), |s| {
            s.parse::<std::net::Ipv4Addr>().is_ok()
        })
    }

    pub fn cel_is_ipv6(value: impl CelValueConv<'a>) -> Result<'a, bool> {
        check_str(value.conv(), "isIpv6", Some(16), |s| {
            s.parse::<std::net::Ipv6Addr>().is_ok()
        })
    }

    pub fn cel_is_uuid(value: impl CelValueConv<'a>) -> Result<'a, bool> {
        check_str(value.conv(), "isUuid", Some(16), |s| {
            s.parse::<uuid::Uuid>().is_ok()
        })
    }

    pub fn cel_is_ulid(value: impl CelValueConv<'a>) -> Result<'a, bool> {
        check_str(value.conv(), "isUlid", Some(16), |s| {
            s.parse::<ulid::Ulid>().is_ok()
        })
    }

    pub fn cel_is_hostname(value: impl CelValueConv<'a>) -> Result<'a, bool> {
        check_str(value.conv(), "isHostname", None, |s| {
            matches!(url::Host::parse(s), Ok(url::Host::Domain(_)))
        })
    }

    pub fn cel_is_uri(value: impl CelValueConv<'a>) -> Result<'a, bool> {
        check_str(value.conv(), "isUri", None, |s| url::Url::parse(s).is_ok())
    }

    pub fn cel_is_email(value: impl CelValueConv<'a>) -> Result<'a, bool> {
        check_str(
            value.conv(),
            "isEmail",
            None,
            email_address::EmailAddress::is_valid,
        )
    }

    pub fn cel_is_nan(value: impl CelValueConv<'a>) -> Result<'a, bool> {
        check_float(value.conv(), "isNaN", f64::is_nan)
    }

    pub fn cel_is_inf(value: impl CelValueConv<'a>) -> Result<'a, bool> {
        check_float(value.conv(), "isInf", f64::is_infinite)
    }

    pub fn cel_size(item: impl CelValueConv<'a>) -> Result<'a, u64> {
        let len = match item.conv() {
            Self::Bytes(b) => b.as_ref().len(),
            Self::String(s) => s.len(),
            Self::List(l) => l.len(),
            Self::Map(m) => m.len(),
            value => return Err(CelError::BadUnaryOperation { op: "size", value }),
        };

        Ok(len as u64)
    }

    pub fn cel_map(
        item: impl CelValueConv<'a>,
        map_fn: impl Fn(CelValue<'a>) -> Result<'a, CelValue<'a>>,
    ) -> Result<'a, CelValue<'a>> {
        let items = items(item.conv(), "map")?;

        Ok(CelValue::List(
            items.iter().cloned().map(map_fn).collect::<Result<_>>()?,
        ))
    }

    pub fn cel_filter(
        item: impl CelValueConv<'a>,
        filter_fn: impl Fn(CelValue<'a>) -> Result<'a, bool>,
    ) -> Result<'a, CelValue<'a>> {
        let items = items(item.conv(), "filter")?;
        let mut kept = Vec::new();

        for item in items.iter() {
            if filter_fn(item.clone())? {
                kept.push(item.clone());
            }
        }

        Ok(CelValue::List(kept.into()))
    }

    pub fn cel_all(
        item: impl CelValueConv<'a>,
        map_fn: impl Fn(CelValue<'a>) -> Result<'a, bool>,
    ) -> Result<'a, bool> {
        for item in items(item.conv(), "all")?.iter() {
            if !map_fn(item.clone())? {
                return Ok(false);
            }
        }

        Ok(true)
    }

    pub fn cel_exists(
        item: impl CelValueConv<'a>,
        map_fn: impl Fn(CelValue<'a>) -> Result<'a, bool>,
    ) -> Result<'a, bool> {
        for item in items(item.conv(), "exists")?.iter() {
            if map_fn(item.clone())? {
                return Ok(true);
            }
        }

        Ok(false)
    }

    pub fn cel_exists_one(
        item: impl CelValueConv<'a>,
        map_fn: impl Fn(CelValue<'a>) -> Result<'a, bool>,
    ) -> Result<'a, bool> {
        let mut seen = false;

        for item in items(item.conv(), "existsOne")?.iter() {
            if map_fn(item.clone())? {
                if seen {
                    return Ok(false);
                }

                seen = true;
            }
        }

        Ok(seen)
    }

    pub fn cel_to_string(item: impl CelValueConv<'a>) -> CelValue<'a> {
        match item.conv() {
            item @ CelValue::String(_) => item,
            CelValue::Bytes(CelBytes::Owned(bytes)) => {
                CelValue::String(CelString::Owned(String::from_utf8_lossy(&bytes).into()))
            }
            CelValue::Bytes(CelBytes::Borrowed(b)) => match String::from_utf8_lossy(b) {
                Cow::Borrowed(b) => CelValue::String(CelString::Borrowed(b)),
                Cow::Owned(o) => CelValue::String(CelString::Owned(o.into())),
            },
            item => CelValue::String(CelString::Owned(item.to_string().into())),
        }
    }

    pub fn cel_to_bytes(item: impl CelValueConv<'a>) -> Result<'a, CelValue<'a>> {
        match item.conv() {
            item @ CelValue::Bytes(_) => Ok(item),
            CelValue::String(CelString::Owned(s)) => Ok(CelValue::Bytes(CelBytes::Owned(
                Bytes::copy_from_slice(s.as_bytes()),
            ))),
            CelValue::String(CelString::Borrowed(s)) => {
                Ok(CelValue::Bytes(CelBytes::Borrowed(s.as_bytes())))
            }
            value => Err(CelError::BadUnaryOperation { op: "bytes", value }),
        }
    }

    pub fn cel_to_int(item: impl CelValueConv<'a>) -> Result<'a, CelValue<'a>> {
        to_number(
            item.conv(),
            "int",
            |s| s.parse().ok().map(NumberTy::I64),
            |n| n.to_i64().map(NumberTy::I64),
        )
    }

    pub fn cel_to_uint(item: impl CelValueConv<'a>) -> Result<'a, CelValue<'a>> {
        to_number(
            item.conv(),
            "uint",
            |s| s.parse().ok().map(NumberTy::U64),
            |n| n.to_u64().map(NumberTy::U64),
        )
    }

    pub fn cel_to_double(item: impl CelValueConv<'a>) -> Result<'a, CelValue<'a>> {
        to_number(
            item.conv(),
            "double",
            |s| s.parse().ok().map(NumberTy::F64),
            |n| n.to_f64().map(NumberTy::F64),
        )
    }

    /// Reads a number or enum as a value of the enum type `tag`, or null when out of range.
    pub fn cel_to_enum(
        item: impl CelValueConv<'a>,
        tag: CelString<'a>,
        vtable: Option<&'static EnumVtable>,
    ) -> Result<'a, CelValue<'a>> {
        let value = match item.conv() {
            CelValue::Number(number) => number.to_i32(),
            CelValue::Enum(CelEnum { value, .. }) => Some(value),
            value => return Err(CelError::BadUnaryOperation { op: "enum", value }),
        };

        Ok(value.map_or(CelValue::Null, |value| {
            CelValue::Enum(CelEnum { tag, value, vtable })
        }))
    }
}
