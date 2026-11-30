mod common;

#[test]
fn names_the_library() {
    assert_eq!(app::name(), common::expected());
}
