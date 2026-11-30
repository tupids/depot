#[test]
fn message_is_short() {
    assert!(app::message().len() < 10);
}
