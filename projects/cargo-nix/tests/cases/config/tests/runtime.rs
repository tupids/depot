#[test]
fn the_environment_reaches_test_runs() {
    assert_eq!(std::env::var("GREETING").unwrap(), "hello");
}
