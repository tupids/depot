#[test]
fn paths_are_relative_to_the_workspace() {
    assert_eq!(paths::location(), "crates/paths/src/lib.rs");
    assert_eq!(file!(), "crates/app/tests/paths.rs");
}

#[test]
fn the_scratch_directory_is_writable() {
    let scratch = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));

    std::fs::write(scratch.join("probe"), "written").unwrap();
}
