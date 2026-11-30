#[test]
fn app_links_through_the_cycle() {
    assert_eq!(app::name(), "app uses shared");
}
