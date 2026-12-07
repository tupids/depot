use tinc::TincService;

mod pb {
    #![allow(clippy::all)]
    tinc::include_proto!("floats");
}

struct Svc {}

#[tonic::async_trait]
impl pb::float_service_server::FloatService for Svc {
    async fn float(
        &self,
        _: tonic::Request<pb::FloatMessageWithNonFinite>,
    ) -> tonic::Result<tonic::Response<pb::FloatMessageWithSomeNonFinite>> {
        Ok(pb::FloatMessageWithSomeNonFinite {
            f32_with_non_finite_serializer: 0.0,
            f64_with_non_finite_serializer: 0.0,
            f32_with_primitive_serializer: 0.0,
            f64_with_primitive_serializer: 0.0,
        }
        .into())
    }
}

#[test]
fn test_parse_floats_message_with_regular_floats_only() {
    let (state, message, tracker) = crate::deserialize::<pb::FloatMessageWithNonFinite>(
        r#"{
        "simple_f32": 0.5,
        "simple_f64": 0.25,
        "rep_f32": [8, 0.125],
        "rep_f64": [32],
        "opt_f32": 0.5,
        "google_f64": 64,
        "map_f32": {"k1": 2.0},
        "map_f64": {"k2": 16.0},
        "variant": {
          "oneof_f64": 0.5
        }
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");
    insta::assert_debug_snapshot!(message, @r#"
    FloatMessageWithNonFinite {
        simple_f32: 0.5,
        simple_f64: 0.25,
        rep_f32: [
            8.0,
            0.125,
        ],
        rep_f64: [
            32.0,
        ],
        opt_f32: Some(
            0.5,
        ),
        opt_f64: None,
        google_f32: None,
        google_f64: Some(
            64.0,
        ),
        map_f32: {
            "k1": 2.0,
        },
        map_f64: {
            "k2": 16.0,
        },
        variant: Some(
            OneofF64(
                0.5,
            ),
        ),
    }
    "#);
    insta::assert_debug_snapshot!(tracker, @r#"
    StructTracker(
        FloatMessageWithNonFiniteTracker {
            simple_f32: Some(
                LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
            ),
            simple_f64: Some(
                LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
            ),
            rep_f32: Some(
                [
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
                ],
            ),
            rep_f64: Some(
                [
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
                ],
            ),
            opt_f32: Some(
                Some(
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
                ),
            ),
            opt_f64: None,
            google_f32: None,
            google_f64: Some(
                Some(
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
                ),
            ),
            map_f32: Some(
                {
                    "k1": LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
                },
            ),
            map_f64: Some(
                {
                    "k2": LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
                },
            ),
            variant: Some(
                OneOfTracker(
                    Some(
                        OneofF64(
                            LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
                        ),
                    ),
                ),
            ),
        },
    )
    "#);

    insta::assert_json_snapshot!(message, @r#"
    {
      "simple_f32": 0.5,
      "simple_f64": 0.25,
      "rep_f32": [
        8.0,
        0.125
      ],
      "rep_f64": [
        32.0
      ],
      "opt_f32": 0.5,
      "opt_f64": null,
      "google_f32": null,
      "google_f64": 64.0,
      "map_f32": {
        "k1": 2.0
      },
      "map_f64": {
        "k2": 16.0
      },
      "variant": {
        "oneof_f64": 0.5
      }
    }
    "#);
}

#[test]
fn test_parse_floats_message_with_special_values() {
    let (state, message, tracker) = crate::deserialize::<pb::FloatMessageWithNonFinite>(
        r#"{
        "simple_f32": "NaN",
        "simple_f64": "Infinity",
        "rep_f32": ["-Infinity", "NaN"],
        "rep_f64": ["Infinity"],
        "opt_f64": "NaN",
        "google_f32": "Infinity",
        "google_f64": "-Infinity",
        "map_f32": {"k1": "NaN"},
        "map_f64": {"k2": "Infinity"},
        "variant": {
          "oneof_f64": "NaN"
        }
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");
    insta::assert_debug_snapshot!(message, @r#"
    FloatMessageWithNonFinite {
        simple_f32: NaN,
        simple_f64: inf,
        rep_f32: [
            -inf,
            NaN,
        ],
        rep_f64: [
            inf,
        ],
        opt_f32: None,
        opt_f64: Some(
            NaN,
        ),
        google_f32: Some(
            inf,
        ),
        google_f64: Some(
            -inf,
        ),
        map_f32: {
            "k1": NaN,
        },
        map_f64: {
            "k2": inf,
        },
        variant: Some(
            OneofF64(
                NaN,
            ),
        ),
    }
    "#);
    insta::assert_debug_snapshot!(tracker, @r#"
    StructTracker(
        FloatMessageWithNonFiniteTracker {
            simple_f32: Some(
                LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
            ),
            simple_f64: Some(
                LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
            ),
            rep_f32: Some(
                [
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
                ],
            ),
            rep_f64: Some(
                [
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
                ],
            ),
            opt_f32: None,
            opt_f64: Some(
                Some(
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
                ),
            ),
            google_f32: Some(
                Some(
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
                ),
            ),
            google_f64: Some(
                Some(
                    LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
                ),
            ),
            map_f32: Some(
                {
                    "k1": LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
                },
            ),
            map_f64: Some(
                {
                    "k2": LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
                },
            ),
            variant: Some(
                OneOfTracker(
                    Some(
                        OneofF64(
                            LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
                        ),
                    ),
                ),
            ),
        },
    )
    "#);

    insta::assert_json_snapshot!(message, @r#"
    {
      "simple_f32": "NaN",
      "simple_f64": "Infinity",
      "rep_f32": [
        "-Infinity",
        "NaN"
      ],
      "rep_f64": [
        "Infinity"
      ],
      "opt_f32": null,
      "opt_f64": "NaN",
      "google_f32": "Infinity",
      "google_f64": "-Infinity",
      "map_f32": {
        "k1": "NaN"
      },
      "map_f64": {
        "k2": "Infinity"
      },
      "variant": {
        "oneof_f64": "NaN"
      }
    }
    "#);
}

#[test]
fn test_check_floats_message_mixed_serializers() {
    let (state, _message, tracker) = crate::deserialize::<pb::FloatMessageWithSomeNonFinite>(
        r#"{
        "f32_with_non_finite_serializer": 0.5,
        "f64_with_non_finite_serializer": 0.25,
        "f32_with_primitive_serializer": 2.0,
        "f64_with_primitive_serializer": 4.0
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");

    insta::assert_debug_snapshot!(tracker, @"
    StructTracker(
        FloatMessageWithSomeNonFiniteTracker {
            f32_with_non_finite_serializer: Some(
                LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f32>>,
            ),
            f64_with_non_finite_serializer: Some(
                LeafTracker<tinc::__private::leaf::FloatWithNonFinite<f64>>,
            ),
            f32_with_primitive_serializer: Some(
                LeafTracker<f32>,
            ),
            f64_with_primitive_serializer: Some(
                LeafTracker<f64>,
            ),
        },
    )
    ");
}

#[test]
fn test_float_service_rest_schema() {
    let svc = pb::float_service_tinc::FloatServiceTinc::new(Svc {});

    insta::assert_json_snapshot!(svc.openapi_schema());
}
