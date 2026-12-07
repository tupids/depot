mod pb {
    #![allow(clippy::all)]
    tinc::include_proto!("recursive");
}

#[test]
fn test_recursive() {
    let (state, message, tracker) = crate::deserialize::<pb::RecursiveMessage>(
        r#"{
        "anothers": [
            {
                "another": null,
                "nested": null
            }
        ],
        "another_optional": null,
        "another_map": {
            "key1": {
                "another": null,
                "nested": null
            },
            "key2": {
                "another": null,
                "nested": {
                    "anothers": [],
                    "another_optional": null,
                    "another_map": {},
                    "depth": 2
                }
            }
        },
        "depth": 1
    }"#,
    );

    assert!(state.errors.is_empty(), "{state:#?}");
    insta::assert_debug_snapshot!(message, @r#"
    RecursiveMessage {
        anothers: [
            AnotherMessage {
                another: None,
                nested: None,
            },
        ],
        another_optional: None,
        another_map: {
            "key1": AnotherMessage {
                another: None,
                nested: None,
            },
            "key2": AnotherMessage {
                another: None,
                nested: Some(
                    RecursiveMessage {
                        anothers: [],
                        another_optional: None,
                        another_map: {},
                        depth: 2,
                    },
                ),
            },
        },
        depth: 1,
    }
    "#);
    insta::assert_debug_snapshot!(tracker, @r#"
    StructTracker(
        RecursiveMessageTracker {
            anothers: Some(
                [
                    StructTracker(
                        AnotherMessageTracker {
                            another: Some(
                                None,
                            ),
                            nested: Some(
                                None,
                            ),
                        },
                    ),
                ],
            ),
            another_optional: Some(
                None,
            ),
            another_map: Some(
                {
                    "key1": StructTracker(
                        AnotherMessageTracker {
                            another: Some(
                                None,
                            ),
                            nested: Some(
                                None,
                            ),
                        },
                    ),
                    "key2": StructTracker(
                        AnotherMessageTracker {
                            another: Some(
                                None,
                            ),
                            nested: Some(
                                Some(
                                    StructTracker(
                                        RecursiveMessageTracker {
                                            anothers: Some(
                                                [],
                                            ),
                                            another_optional: Some(
                                                None,
                                            ),
                                            another_map: Some(
                                                {},
                                            ),
                                            depth: Some(
                                                LeafTracker<i32>,
                                            ),
                                        },
                                    ),
                                ),
                            ),
                        },
                    ),
                },
            ),
            depth: Some(
                LeafTracker<i32>,
            ),
        },
    )
    "#);

    insta::assert_json_snapshot!(message, @r#"
    {
      "anothers": [
        {
          "another": null,
          "nested": null
        }
      ],
      "another_optional": null,
      "another_map": {
        "key1": {
          "another": null,
          "nested": null
        },
        "key2": {
          "another": null,
          "nested": {
            "anothers": [],
            "another_optional": null,
            "another_map": {},
            "depth": 2
          }
        }
      },
      "depth": 1
    }
    "#);
}
