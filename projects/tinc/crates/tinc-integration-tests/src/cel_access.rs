use prost_types::value::Kind;
use tinc::__private::{TincValidate, TrackerSharedState, ValidationError};

mod pb {
    #![allow(clippy::all)]
    tinc::include_proto!("cel_access");
}

/// The messages of the errors that validating `message` reports.
fn errors<T: TincValidate>(message: &T) -> Result<Vec<String>, ValidationError>
where
    T::Tracker: tinc::__private::TrackerWrapper,
{
    let mut state = TrackerSharedState::default();
    state.in_scope(|| message.validate(None))?;
    Ok(state
        .errors
        .iter()
        .map(|e| e.message().to_owned())
        .collect())
}

fn oneof(pick: pb::oneof_access::Pick, inner: pb::inner::Choice) -> pb::OneofAccess {
    pb::OneofAccess {
        pick: Some(pick),
        inner: Some(pb::Inner {
            choice: Some(inner),
        }),
    }
}

#[test]
fn oneof_variants() {
    use pb::inner::Choice;
    use pb::oneof_access::Pick;

    let valid = oneof(Pick::Label("abc".into()), Choice::Number(1));
    assert_eq!(errors(&valid).unwrap(), Vec::<String>::new());

    let short = oneof(Pick::Label("ab".into()), Choice::Number(0));
    assert_eq!(
        errors(&short).unwrap(),
        [
            "inner number must be positive",
            "label must be at least 3 long, got ab"
        ]
    );

    // Reading a variant that is not set is an evaluation error.
    let other = oneof(Pick::Count(1), Choice::Number(1));
    let error = errors(&other).unwrap_err().to_string();
    assert!(
        error.contains("bad access when trying to member label"),
        "{error}"
    );
}

fn value(kind: Kind) -> prost_types::Value {
    prost_types::Value { kind: Some(kind) }
}

fn well_known() -> pb::WellKnownCel {
    pb::WellKnownCel {
        at: Some(prost_types::Timestamp {
            seconds: 1_746_316_800,
            nanos: 0,
        }),
        wait: Some(prost_types::Duration {
            seconds: 1,
            nanos: 500_000_000,
        }),
        meta: Some(prost_types::Struct {
            fields: [("name".to_owned(), value(Kind::StringValue("troy".into())))].into(),
        }),
        value: Some(value(Kind::StringValue("hi".into()))),
        list: Some(prost_types::ListValue {
            values: vec![value(Kind::BoolValue(true)), value(Kind::NumberValue(2.0))],
        }),
    }
}

#[test]
fn out_of_range_duration_is_null() {
    let mut message = well_known();
    message.wait = Some(prost_types::Duration {
        seconds: i64::MAX,
        nanos: 0,
    });
    assert_eq!(errors(&message).unwrap(), ["wait must be 1.5 seconds"]);
}

#[test]
fn well_known_values() {
    assert_eq!(errors(&well_known()).unwrap(), Vec::<String>::new());

    let mut message = well_known();
    message.at.as_mut().unwrap().seconds = 0;
    message.wait.as_mut().unwrap().nanos = 0;
    message
        .meta
        .as_mut()
        .unwrap()
        .fields
        .insert("x".into(), value(Kind::NullValue(0)));
    message.value = Some(value(Kind::NumberValue(1.0)));
    message.list.as_mut().unwrap().values.pop();
    assert_eq!(
        errors(&message).unwrap(),
        [
            "at must be in 2025, got 1970-01-01 00:00:00 +00:00",
            "wait must be 1.5 seconds",
            "meta must name troy",
            "value must be hi",
            "list must hold true and one other item",
        ]
    );
}
