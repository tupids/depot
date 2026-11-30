#[test]
fn dev_dependency_features_are_on() {
    assert!(text::features().contains("testing"));
}
