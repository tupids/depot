mod pb {
    #![allow(clippy::all)]
    tinc::include_proto!("optional_fields");
}

#[test]
fn test_optional_primitives_all_some() {
    let (state, message, _tracker) = crate::deserialize::<pb::OptionalPrimitives>(
        r#"{
        "opt_string": "hello",
        "opt_int32": 42,
        "opt_int64": 100,
        "opt_uint32": 200,
        "opt_uint64": 300,
        "opt_float": 0.5,
        "opt_double": 1.5,
        "opt_bool": true,
        "opt_bytes": "aGVsbG8="
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");
    insta::assert_json_snapshot!(message);
}

#[test]
fn test_optional_primitives_all_none() {
    let (state, message, _tracker) = crate::deserialize::<pb::OptionalPrimitives>(r#"{}"#);

    assert!(state.errors.is_empty(), "{state:#?}");
    insta::assert_json_snapshot!(message);
}

#[test]
fn test_optional_primitives_invalid_string() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalPrimitives>(
        r#"{
        "opt_string": ""
    }"#,
    );

    insta::assert_debug_snapshot!(state);
}

#[test]
fn test_optional_primitives_invalid_int32() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalPrimitives>(
        r#"{
        "opt_int32": -5
    }"#,
    );

    insta::assert_debug_snapshot!(state);
}

#[test]
fn test_optional_primitives_invalid_float() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalPrimitives>(
        r#"{
        "opt_float": 1.5
    }"#,
    );

    insta::assert_debug_snapshot!(state);
}

#[test]
fn test_wrapper_types_all_set() {
    let (state, message, _tracker) = crate::deserialize::<pb::WrapperTypes>(
        r#"{
        "string_value": "wrapped",
        "int32_value": 42,
        "int64_value": 100,
        "uint32_value": 200,
        "uint64_value": 300,
        "float_value": 3.14,
        "double_value": 2.718,
        "bool_value": true,
        "bytes_value": "d29ybGQ="
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");
    insta::assert_json_snapshot!(message);
}

#[test]
fn test_wrapper_types_all_omitted() {
    let (state, message, _tracker) = crate::deserialize::<pb::WrapperTypes>(r#"{}"#);

    insta::assert_debug_snapshot!(state);
    insta::assert_json_snapshot!(message);
}

#[test]
fn test_json_omittable_required_field_missing() {
    let (state, _message, _tracker) = crate::deserialize::<pb::JsonOmittableOptions>(r#"{}"#);

    insta::assert_debug_snapshot!(state);
}

#[test]
fn test_json_omittable_all_provided() {
    let (state, message, _tracker) = crate::deserialize::<pb::JsonOmittableOptions>(
        r#"{
        "required_field": "required",
        "omittable_true": "value1",
        "omittable_false": "value2",
        "omittable_true_but_serialize": "value3",
        "optional_default": "value4",
        "optional_omittable_true": "value5"
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");
    insta::assert_json_snapshot!(message);
}

#[test]
fn test_json_omittable_serialization() {
    let message = pb::JsonOmittableOptions {
        required_field: "required".to_string(),
        omittable_true: String::new(),
        omittable_false: String::new(),
        omittable_true_but_serialize: String::new(),
        optional_default: None,
        optional_omittable_true: None,
    };

    insta::assert_json_snapshot!(message);
}

#[test]
fn test_nested_optional_with_inner() {
    let (state, message, _tracker) = crate::deserialize::<pb::NestedOptional>(
        r#"{
        "inner": {
            "name": "test",
            "value": 42
        }
    }"#,
    );

    insta::assert_debug_snapshot!(state);
    insta::assert_json_snapshot!(message);
}

#[test]
fn test_nested_optional_inner_invalid() {
    let (state, _message, _tracker) = crate::deserialize::<pb::NestedOptional>(
        r#"{
        "inner": {
            "name": ""
        }
    }"#,
    );

    insta::assert_debug_snapshot!(state);
}

#[test]
fn test_nested_optional_repeated() {
    let (state, message, _tracker) = crate::deserialize::<pb::NestedOptional>(
        r#"{
        "items": [
            {"name": "first"},
            {"name": "second", "value": 10}
        ]
    }"#,
    );

    insta::assert_debug_snapshot!(state);
    insta::assert_json_snapshot!(message);
}

#[test]
fn test_nested_optional_map() {
    let (state, message, _tracker) = crate::deserialize::<pb::NestedOptional>(
        r#"{
        "map_items": {
            "key1": {"name": "value1"},
            "key2": {"name": "value2", "value": 99}
        }
    }"#,
    );

    insta::assert_debug_snapshot!(state);
    insta::assert_json_snapshot!(message);
}

#[test]
fn test_optional_with_constraints_valid_email() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalWithConstraints>(
        r#"{
        "email": "test@example.com"
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");
}

#[test]
fn test_optional_with_constraints_invalid_email() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalWithConstraints>(
        r#"{
        "email": "not-an-email"
    }"#,
    );

    insta::assert_debug_snapshot!(state);
}

#[test]
fn test_optional_with_constraints_valid_uuid() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalWithConstraints>(
        r#"{
        "uuid": "550e8400-e29b-41d4-a716-446655440000"
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");
}

#[test]
fn test_optional_with_constraints_invalid_uuid() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalWithConstraints>(
        r#"{
        "uuid": "not-a-uuid"
    }"#,
    );

    insta::assert_debug_snapshot!(state);
}

#[test]
fn test_optional_with_constraints_valid_ipv4() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalWithConstraints>(
        r#"{
        "ipv4": "192.168.1.1"
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");
}

#[test]
fn test_optional_with_constraints_invalid_ipv4() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalWithConstraints>(
        r#"{
        "ipv4": "999.999.999.999"
    }"#,
    );

    insta::assert_debug_snapshot!(state);
}

#[test]
fn test_optional_with_constraints_percentage_valid() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalWithConstraints>(
        r#"{
        "percentage": 50.5
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");
}

#[test]
fn test_optional_with_constraints_percentage_invalid() {
    let (state, _message, _tracker) = crate::deserialize::<pb::OptionalWithConstraints>(
        r#"{
        "percentage": 150.0
    }"#,
    );

    insta::assert_debug_snapshot!(state);
}
