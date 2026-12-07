use tinc::__private::{TincValidate, TrackerSharedState};

mod pb {
    #![allow(clippy::all)]
    tinc::include_proto!("cel_functions");
}

fn valid() -> pb::CelFunctions {
    pb::CelFunctions {
        count: 3,
        numbers: vec![1, 2, 3],
        label: "abyz".into(),
        labels: vec!["abyz".into()],
        email: "troy@example.com".into(),
        host: "example.com".into(),
        id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".into(),
        link: "https://example.com".into(),
        ratio: 0.5,
        color: pb::Color::Red.into(),
        scores: [("bob".to_owned(), 1)].into(),
        fixed: 7,
        sfixed: -1,
    }
}

/// The messages of the errors that validating `message` reports.
fn errors(message: &pb::CelFunctions) -> Vec<String> {
    let mut state = TrackerSharedState::default();
    state.in_scope(|| message.validate(None)).unwrap();
    state
        .errors
        .iter()
        .map(|e| e.message().to_owned())
        .collect()
}

#[test]
fn valid_message_passes() {
    assert_eq!(errors(&valid()), Vec::<String>::new());
}

#[test]
fn each_check_fails_alone() {
    type Change = fn(&mut pb::CelFunctions);

    let cases: Vec<(Change, Vec<&str>)> = vec![
        (
            |m| m.count = 5,
            vec!["count - 1 must be 2, got 4", "12 / count must be 4"],
        ),
        (
            |m| m.count = 4,
            vec![
                "count - 1 must be 2, got 3",
                "12 / count must be 4",
                "count % 2 must be 1",
            ],
        ),
        (
            |m| m.numbers = vec![2, 3, 3],
            vec![
                "exactly one number must be 3",
                "two numbers must be above 1",
                "the first number must be 1",
            ],
        ),
        (
            |m| m.numbers = vec![1, -2, 3],
            vec![
                "all numbers must be positive",
                "two numbers must be above 1",
            ],
        ),
        (|m| m.numbers = vec![1, 3, 5], vec!["a number must be even"]),
        (
            |m| m.numbers = vec![1, 2, 4],
            vec![
                "exactly one number must be 3",
                "a number times ten must be 30",
            ],
        ),
        (
            |m| m.label = "abxyz".into(),
            vec!["label must be in labels"],
        ),
        (
            |m| m.label = "Abyz".into(),
            vec![
                "label must start with ab",
                "label `Abyz` must be lowercase letters",
                "label must be a key of the constant map",
                "label must be in labels",
            ],
        ),
        (|m| m.email = "troy".into(), vec!["email must be an email"]),
        (|m| m.host = "127.0.0.1".into(), vec![]),
        (|m| m.host = "::1".into(), vec![]),
        (
            |m| m.host = "not a host".into(),
            vec!["host must be a hostname, ipv4 or ipv6"],
        ),
        (
            |m| m.id = "67e55044-10b1-426f-9247-bb680e5fe0c8".into(),
            vec![],
        ),
        (|m| m.id = "nope".into(), vec!["id must be a uuid or ulid"]),
        (|m| m.link = "nope".into(), vec!["link must be a uri"]),
        (|m| m.ratio = f64::NAN, vec!["ratio must be finite"]),
        (|m| m.ratio = f64::INFINITY, vec!["ratio must be finite"]),
        (
            |m| m.color = 7,
            vec!["color must be a known color, got null"],
        ),
        (
            |m| m.scores = [("b".to_owned(), 1)].into(),
            vec!["score keys must be long", "scores must have bob"],
        ),
        (
            |m| m.fixed = 1,
            vec!["fixed must be an integer above 1, got 1"],
        ),
        (|m| m.sfixed = 1, vec!["sfixed must be negative, got 1"]),
    ];

    for (i, (change, expected)) in cases.into_iter().enumerate() {
        let mut message = valid();
        change(&mut message);
        assert_eq!(errors(&message), expected, "case {i}");
    }
}
