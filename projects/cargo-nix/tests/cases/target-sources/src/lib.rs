mod store;

/// The library's name.
///
/// ```
/// assert_eq!(app::name(), "library");
/// ```
pub fn name() -> &'static str {
    store::NAME
}
