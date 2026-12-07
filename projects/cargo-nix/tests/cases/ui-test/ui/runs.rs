//@ run-pass
// Its tests run, and can use the package's dev-dependencies.
#[test]
fn doubles() {
    assert_eq!(shapes::double(helper::three()), 6);
}
