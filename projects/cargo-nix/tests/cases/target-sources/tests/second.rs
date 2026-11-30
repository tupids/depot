mod common;

#[test]
fn also_names_the_library() {
    assert_eq!(app::name(), common::expected());
}
