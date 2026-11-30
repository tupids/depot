/// The features of this build of the crate.
pub fn side() -> &'static str {
    match (cfg!(feature = "host-side"), cfg!(feature = "target-side")) {
        (true, true) => "both",
        (true, false) => "host",
        (false, true) => "target",
        (false, false) => "none",
    }
}
