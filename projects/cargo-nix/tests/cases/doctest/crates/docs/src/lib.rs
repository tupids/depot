/// The line the crate prints.
///
/// ```
/// assert_eq!(docs::line(), "docs");
/// ```
///
/// ```should_panic
/// assert!(docs::line().is_empty());
/// ```
///
/// ```compile_fail,E0308
/// let number: u32 = docs::line();
/// ```
///
/// ```no_run
/// loop {}
/// ```
///
/// ```ignore
/// this is not compiled
/// ```
///
/// ```text
/// this is not Rust
/// ```
///
/// A doctest that returns a result fails on an error.
///
/// ```
/// let value: u32 = "7".parse()?;
/// assert_eq!(value, 7);
/// # Ok::<(), std::num::ParseIntError>(())
/// ```
///
/// A doctest can ask for a crate of its own.
///
/// ```standalone_crate
/// assert_eq!(docs::line(), "docs");
/// ```
///
/// Or bring its own tests.
///
/// ```test_harness
/// #[test]
/// fn inner() {
///     assert_eq!(docs::line(), "docs");
/// }
/// ```
///
/// A failing one is expected to fail.
///
/// ```test_harness,should_panic
/// #[test]
/// fn inner() {
///     assert_eq!(docs::line(), "other");
/// }
/// ```
///
/// And one that is only compiled never runs.
///
/// ```test_harness,no_run
/// #[test]
/// fn inner() {
///     panic!("a no_run doctest runs");
/// }
/// ```
pub fn line() -> &'static str {
    "docs"
}
