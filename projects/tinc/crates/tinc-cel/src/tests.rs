use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use bytes::Bytes;
use chrono::{DateTime, Duration};

use crate::*;

fn list(items: &[i32]) -> CelValue<'static> {
    CelValue::List(items.iter().map(|i| i.conv()).collect())
}

fn map(pairs: &[(i32, i32)]) -> CelValue<'static> {
    CelValue::Map(pairs.iter().map(|(k, v)| (k.conv(), v.conv())).collect())
}

fn owned(s: &str) -> CelValue<'static> {
    CelValue::String(CelString::Owned(s.into()))
}

fn bad_op(
    left: CelValue<'static>,
    right: CelValue<'static>,
    op: &'static str,
) -> CelError<'static> {
    CelError::BadOperation { left, right, op }
}

fn bad_unary(value: CelValue<'static>, op: &'static str) -> CelError<'static> {
    CelError::BadUnaryOperation { op, value }
}

fn out_of_range(op: &'static str) -> CelError<'static> {
    CelError::NumberOutOfRange { op }
}

#[test]
fn strings_and_bytes_compare_by_content() {
    assert_eq!(CelString::Borrowed("foo"), CelString::Owned("foo".into()));
    assert_ne!(CelString::Borrowed("foo"), CelString::Borrowed("bar"));
    assert_eq!(
        CelBytes::Borrowed(b"ab"),
        CelBytes::Owned(Bytes::from_static(b"ab"))
    );
    assert_ne!(CelBytes::from(vec![1u8]), CelBytes::from(&vec![2u8]));
    assert_eq!("ab".conv(), b"ab".conv());
    assert_eq!(
        "a".conv().partial_cmp(&b"b".conv()),
        Some(std::cmp::Ordering::Less)
    );
    assert_eq!(1i32.conv().partial_cmp(&"a".conv()), None);
}

#[test]
fn equality_across_types() {
    assert_eq!(
        CelValue::Duration(Duration::milliseconds(1500)),
        1.5f64.conv()
    );
    assert_eq!(CelValue::Enum(CelEnum::new("a".into(), 3)), 3i32.conv());
    assert_eq!(1u64.conv(), 1i32.conv());
    assert_eq!(1.0f64.conv(), 1i64.conv());
    assert_eq!(CelValue::Null, ().conv());
    assert_ne!(CelValue::Null, false.conv());
    assert_eq!(list(&[1, 2]), list(&[1, 2]));
    assert_eq!(map(&[(1, 2)]), map(&[(1, 2)]));
    assert_eq!(owned("x"), String::from("x"));
    assert_eq!(
        CelValue::Bytes(CelBytes::Borrowed(b"x")),
        Bytes::from_static(b"x")
    );
    assert_eq!(CelValue::Bytes(CelBytes::Borrowed(b"x")), vec![b'x']);
}

#[test]
fn access() {
    assert_eq!(
        CelValue::cel_access(map(&[(1, 10), (2, 20)]), 2i32),
        Ok(20i32.conv())
    );
    assert_eq!(
        CelValue::cel_access(map(&[]), 3i32),
        Err(CelError::MapKeyNotFound(3i32.conv()))
    );
    assert_eq!(
        CelValue::cel_access(list(&[1, 2, 3]), 1u32),
        Ok(2i32.conv())
    );
    assert_eq!(
        CelValue::cel_access(list(&[1, 2, 3]), 5i32),
        Err(CelError::IndexOutOfBounds(5, 3))
    );
    assert_eq!(
        CelValue::cel_access(list(&[]), "x"),
        Err(CelError::IndexWithBadIndex("x".conv()))
    );
    assert_eq!(
        CelValue::cel_access("s", 0i32),
        Err(CelError::BadAccess {
            member: 0i32.conv(),
            container: "s".conv()
        })
    );

    assert_eq!(array_access(&[1, 2], 1i32), Ok(&2));
    assert_eq!(
        array_access(&[1, 2], 9i32),
        Err(CelError::IndexOutOfBounds(9, 2))
    );
    assert!(array_contains(&[1i32, 2], 2i32));
    assert!(!array_contains(&[Bytes::from_static(b"a")], b"b"));

    let hash = HashMap::from([(1i32, "a"), (2, "b")]);

    assert_eq!(map_access(&hash, 2i32), Ok(&"b"));
    assert!(map_contains(&hash, 1i32));
    assert!(!map_contains(&hash, "1"));
    let tree = BTreeMap::from([(String::from("k"), 1)]);

    assert_eq!(map_access(&tree, "k"), Ok(&1));
    assert_eq!(
        map_access(&tree, "x"),
        Err(CelError::MapKeyNotFound("x".conv()))
    );
}

#[test]
fn arithmetic() {
    assert_eq!(CelValue::cel_add(3i32, 4i32), Ok(7i32.conv()));
    assert_eq!(CelValue::cel_add("foo", "bar"), Ok(owned("foobar")));
    assert_eq!(CelValue::cel_add(b"ab", b"cd"), Ok(b"abcd".conv()));
    assert_eq!(CelValue::cel_add(list(&[1]), list(&[2])), Ok(list(&[1, 2])));
    assert_eq!(
        CelValue::cel_add(map(&[(1, 1)]), map(&[(2, 2)])),
        Ok(map(&[(1, 1), (2, 2)]))
    );
    assert_eq!(
        CelValue::cel_add(1i32, "x"),
        Err(bad_op(1i32.conv(), "x".conv(), "+"))
    );
    assert_eq!(CelValue::cel_sub(10i32, 3i32), Ok(7i32.conv()));
    assert_eq!(CelValue::cel_mul(6i32, 7i32), Ok(42i32.conv()));
    assert_eq!(CelValue::cel_div(8i32, 2i32), Ok(4i32.conv()));
    assert_eq!(CelValue::cel_rem(9i32, 4i32), Ok(1i32.conv()));
    assert_eq!(
        CelValue::cel_div("a", 1i32),
        Err(bad_op("a".conv(), 1i32.conv(), "/"))
    );
    assert_eq!(CelValue::cel_neg(5i32), Ok((-5i32).conv()));
    assert_eq!(CelValue::cel_neg("x"), Err(bad_unary("x".conv(), "-")));
}

#[test]
fn number_ops() {
    use NumberTy::*;

    let cases: [(Result<NumberTy, CelError>, Result<NumberTy, CelError>); 16] = [
        (I64(1).cel_add(I64(2)), Ok(I64(3))),
        (I64(i64::MAX).cel_add(I64(1)), Err(out_of_range("addition"))),
        (U64(1).cel_add(I64(2)), Ok(I64(3))),
        (F64(1.5).cel_add(U64(1)), Ok(F64(2.5))),
        (U64(0).cel_sub(U64(1)), Err(out_of_range("subtraction"))),
        (I64(0).cel_sub(I64(1)), Ok(I64(-1))),
        (
            U64(u64::MAX).cel_mul(U64(2)),
            Err(out_of_range("multiplication")),
        ),
        (
            I64(1).cel_div(I64(0)),
            Err(out_of_range("division by zero")),
        ),
        (U64(7).cel_div(U64(2)), Ok(U64(3))),
        (F64(1.0).cel_div(F64(4.0)), Ok(F64(0.25))),
        (
            I64(1).cel_rem(U64(0)),
            Err(out_of_range("remainder by zero")),
        ),
        (I64(7).cel_rem(I64(4)), Ok(I64(3))),
        (F64(7.0).cel_rem(F64(4.0)), Err(out_of_range("remainder"))),
        (U64(5).cel_neg(), Ok(I64(-5))),
        (I64(i64::MIN).cel_neg(), Err(out_of_range("negation"))),
        (U64(u64::MAX).cel_neg(), Err(out_of_range("negation"))),
    ];

    for (i, (got, want)) in cases.into_iter().enumerate() {
        assert_eq!(got, want, "case {i}");
    }

    assert!(I64(1) < U64(2));
    assert!(F64(1.5) > I64(1));
    assert_eq!(F64(0.1 + 0.2), F64(0.3));
    assert_eq!(U64(u64::MAX).partial_cmp(&I64(-1)), None);
    assert_eq!(NumberTy::from(1.5f32), F64(1.5));
}

#[test]
fn comparisons() {
    assert_eq!(CelValue::cel_lt(1i32, 2i32), Ok(true));
    assert_eq!(CelValue::cel_lte(2i32, 2i32), Ok(true));
    assert_eq!(CelValue::cel_gt(1i32, 2i32), Ok(false));
    assert_eq!(CelValue::cel_gte("b", "a"), Ok(true));
    assert_eq!(
        CelValue::cel_lt(1i32, "a"),
        Err(bad_op(1i32.conv(), "a".conv(), "<"))
    );
    assert_eq!(
        CelValue::cel_lt(
            CelValue::Duration(Duration::seconds(1)),
            CelValue::Duration(Duration::seconds(2))
        ),
        Ok(true)
    );
    let early = DateTime::parse_from_rfc3339("2020-01-01T00:00:00+00:00").unwrap();
    let late = DateTime::parse_from_rfc3339("2025-01-01T00:00:00+02:00").unwrap();
    assert_eq!(
        CelValue::cel_gt(CelValue::Timestamp(late), CelValue::Timestamp(early)),
        Ok(true)
    );
    assert_eq!(CelValue::cel_eq(1i32, 1u64), Ok(true));
    assert_eq!(CelValue::cel_neq(1i32, 2i32), Ok(true));
}

#[test]
fn contains_and_prefixes() {
    assert_eq!(CelValue::cel_in(2i32, list(&[1, 2])), Ok(true));
    assert_eq!(CelValue::cel_in(3i32, map(&[(3, 0)])), Ok(true));
    assert_eq!(CelValue::cel_in("ell", "hello"), Ok(true));
    assert_eq!(CelValue::cel_in("", "hello"), Ok(true));
    assert_eq!(CelValue::cel_in(b"x", "hello"), Ok(false));
    assert_eq!(
        CelValue::cel_in(1i32, 2i32),
        Err(bad_op(1i32.conv(), 2i32.conv(), "in"))
    );
    assert_eq!(CelValue::cel_contains(list(&[1]), 1i32), Ok(true));
    assert_eq!(
        CelValue::cel_contains(1i32, 2i32),
        Err(bad_op(1i32.conv(), 2i32.conv(), "contains"))
    );
    assert_eq!(CelValue::cel_starts_with("hello", "he"), Ok(true));
    assert_eq!(CelValue::cel_ends_with(b"hello", "lo"), Ok(true));
    assert_eq!(
        CelValue::cel_ends_with(1i32, "lo"),
        Err(bad_op(1i32.conv(), "lo".conv(), "endsWith"))
    );
}

#[test]
fn string_checks() {
    let regex = regex::Regex::new("^a+$").unwrap();

    assert_eq!(CelValue::cel_matches("aaa", &regex), Ok(true));
    assert_eq!(CelValue::cel_matches(&[0xffu8][..], &regex), Ok(false));
    assert_eq!(
        CelValue::cel_matches(1i32, &regex),
        Err(bad_unary(1i32.conv(), "matches"))
    );

    type Check = fn(&'static str) -> Result<bool, CelError<'static>>;
    let checks: [(Check, &str, &str); 7] = [
        (CelValue::cel_is_ipv4, "127.0.0.1", "::1"),
        (CelValue::cel_is_ipv6, "::1", "127.0.0.1"),
        (
            CelValue::cel_is_uuid,
            "67e55044-10b1-426f-9247-bb680e5fe0c8",
            "nope",
        ),
        (CelValue::cel_is_ulid, "01ARZ3NDEKTSV4RRFFQ69G5FAV", "nope"),
        (CelValue::cel_is_hostname, "example.com", "127.0.0.1"),
        (CelValue::cel_is_uri, "https://example.com", "not a uri"),
        (CelValue::cel_is_email, "a@example.com", "a@"),
    ];
    for (check, valid, invalid) in checks {
        assert_eq!(check(valid), Ok(true), "{valid}");
        assert_eq!(check(invalid), Ok(false), "{invalid}");
    }

    assert_eq!(CelValue::cel_is_ipv4(&[1u8, 2, 3, 4][..]), Ok(true));
    assert_eq!(CelValue::cel_is_uuid(&[0u8; 16][..]), Ok(true));
    assert_eq!(CelValue::cel_is_email(b"a@example.com"), Ok(true));
    assert_eq!(
        CelValue::cel_is_uri(1i32),
        Err(bad_unary(1i32.conv(), "isUri"))
    );

    assert_eq!(CelValue::cel_is_nan(f64::NAN), Ok(true));
    assert_eq!(CelValue::cel_is_nan(1i32), Ok(false));
    assert_eq!(CelValue::cel_is_inf(f64::INFINITY), Ok(true));
    assert_eq!(
        CelValue::cel_is_inf("x"),
        Err(bad_unary("x".conv(), "isInf"))
    );
}

#[test]
fn comprehensions() {
    fn even(v: CelValue<'static>) -> Result<bool, CelError<'static>> {
        Ok(CelValue::cel_rem(v, 2i32)? == 0i32)
    }

    assert_eq!(CelValue::cel_size(list(&[1, 2])), Ok(2));
    assert_eq!(CelValue::cel_size("héllo"), Ok(6));
    assert_eq!(
        CelValue::cel_size(1i32),
        Err(bad_unary(1i32.conv(), "size"))
    );
    assert_eq!(
        CelValue::cel_map(list(&[1, 2]), |v| CelValue::cel_mul(v, 10i32)),
        Ok(list(&[10, 20]))
    );
    assert_eq!(CelValue::cel_map(map(&[(1, 0)]), Ok), Ok(list(&[1])));
    assert_eq!(
        CelValue::cel_filter(list(&[1, 2, 3, 4]), even),
        Ok(list(&[2, 4]))
    );
    assert_eq!(CelValue::cel_all(list(&[2, 4]), even), Ok(true));
    assert_eq!(CelValue::cel_all(map(&[(2, 0), (3, 0)]), even), Ok(false));
    assert_eq!(CelValue::cel_exists(list(&[1, 2]), even), Ok(true));
    assert_eq!(CelValue::cel_exists(list(&[1, 3]), even), Ok(false));
    assert_eq!(CelValue::cel_exists_one(list(&[1, 2]), even), Ok(true));
    assert_eq!(CelValue::cel_exists_one(list(&[2, 4]), even), Ok(false));
    assert_eq!(CelValue::cel_exists_one(list(&[]), even), Ok(false));

    let fails = |_| Err(out_of_range("x"));

    assert_eq!(CelValue::cel_all(list(&[1]), fails), Err(out_of_range("x")));
    assert_eq!(
        CelValue::cel_exists(list(&[1]), fails),
        Err(out_of_range("x"))
    );
    for (op, result) in [
        ("all", CelValue::cel_all(1i32, even)),
        ("exists", CelValue::cel_exists(1i32, even)),
        ("existsOne", CelValue::cel_exists_one(1i32, even)),
    ] {
        assert_eq!(result, Err(bad_unary(1i32.conv(), op)));
    }
}

#[test]
fn conversions() {
    assert_eq!(CelValue::cel_to_string(b"hi"), "hi".conv());
    assert_eq!(CelValue::cel_to_string(&[0xffu8][..]), owned("\u{FFFD}"));
    assert_eq!(
        CelValue::cel_to_string(Bytes::from_static(b"x")),
        owned("x")
    );
    assert_eq!(CelValue::cel_to_string(1.5f64), owned("1.50"));
    assert_eq!(CelValue::cel_to_bytes("hi"), Ok(b"hi".conv()));
    assert_eq!(
        CelValue::cel_to_bytes(1i32),
        Err(bad_unary(1i32.conv(), "bytes"))
    );

    assert_eq!(CelValue::cel_to_int("42"), Ok(42i32.conv()));
    assert_eq!(CelValue::cel_to_int("x"), Ok(CelValue::Null));
    assert_eq!(CelValue::cel_to_int(3.9f64), Ok(3i32.conv()));
    assert_eq!(CelValue::cel_to_int(u64::MAX), Ok(CelValue::Null));
    assert_eq!(CelValue::cel_to_uint(-1i32), Ok(CelValue::Null));
    assert_eq!(CelValue::cel_to_uint("7"), Ok(7u32.conv()));
    assert_eq!(
        CelValue::cel_to_uint(b"7"),
        Err(bad_unary(b"7".conv(), "uint"))
    );
    assert_eq!(CelValue::cel_to_double(2i32), Ok(2.0f64.conv()));
    assert_eq!(CelValue::cel_to_double("1.5"), Ok(1.5f64.conv()));

    let tag = CelString::Borrowed("a.B");

    assert_eq!(
        CelValue::cel_to_enum(1i32, tag.clone(), None),
        Ok(CelValue::Enum(CelEnum::new(tag.clone(), 1)))
    );
    assert_eq!(
        CelValue::cel_to_enum(i64::MAX, tag.clone(), None),
        Ok(CelValue::Null)
    );
    assert_eq!(
        CelValue::cel_to_enum("x", tag, None),
        Err(bad_unary("x".conv(), "enum"))
    );
}

#[test]
fn enum_vtable() {
    static VTABLE: EnumVtable = EnumVtable {
        is_valid: |v| v == 1,
        to_serde: |_| CelValue::String("serde".into()),
        to_proto: |_| CelValue::String("PROTO".into()),
    };

    let valid = CelEnum {
        tag: "a".into(),
        value: 1,
        vtable: Some(&VTABLE),
    };

    CelMode::Serde.set();
    assert_eq!(valid.into_string(), "serde".conv());
    CelMode::Proto.set();
    assert_eq!(valid.into_string(), "PROTO".conv());
    assert!(valid.is_valid());
    assert!(!CelEnum { value: 2, ..valid }.is_valid());
    assert_eq!(CelEnum::new("a".into(), 7).into_string(), 7i32.conv());
}

#[test]
fn display() {
    let ts = DateTime::parse_from_rfc3339("2025-05-04T00:00:00+00:00").unwrap();
    let values = [
        false.conv(),
        42i32.conv(),
        "foo".conv(),
        b"bar".conv(),
        list(&[1, 2]),
        CelValue::Map(Arc::from([(1i32.conv(), "x".conv())])),
        CelValue::Null,
        CelValue::Duration(Duration::seconds(5)),
        CelValue::Timestamp(ts),
    ];
    let rendered = values.map(|v| v.to_string()).join("\n");

    insta::assert_snapshot!(rendered, @r"
    false
    42
    foo
    [98, 97, 114]
    [1, 2]
    {1: x}
    null
    PT5S
    2025-05-04 00:00:00 +00:00
    ");
}

#[test]
fn truthiness() {
    let epoch = DateTime::parse_from_rfc3339("1970-01-01T00:00:00+00:00").unwrap();

    for (value, want) in [
        (true.conv(), true),
        (0i32.conv(), false),
        ("".conv(), false),
        (b"x".conv(), true),
        (list(&[]), false),
        (map(&[(1, 1)]), true),
        (CelValue::Null, false),
        (CelValue::Duration(Duration::zero()), false),
        (CelValue::Timestamp(epoch), false),
        (CelValue::Enum(CelEnum::new("a".into(), 1)), false),
    ] {
        assert_eq!(value.to_bool(), want, "{value:?}");
    }

    assert!(to_bool(Some(true)));
    assert!(!to_bool(None::<bool>));
    assert!(to_bool(vec![1]));
    assert!(!to_bool(HashMap::<i32, i32>::new()));
    assert!(!to_bool(BTreeMap::<i32, i32>::new()));
    assert!(to_bool("x"));
    assert!(!to_bool(String::new()));
    assert!(to_bool(&[1][..]));
    assert!(!to_bool(Bytes::new()));
}
