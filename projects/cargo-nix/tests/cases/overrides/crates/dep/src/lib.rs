pub fn name() -> &'static str {
    if cfg!(feature = "loud") {
        "LOUD"
    } else {
        "quiet"
    }
}

/// Set in the compiler's environment by an override, when there is one.
pub fn tag() -> &'static str {
    option_env!("DEP_TAG").unwrap_or("untagged")
}
