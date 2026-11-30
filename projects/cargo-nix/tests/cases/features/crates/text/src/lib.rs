/// The features this build has, in a fixed order.
pub fn features() -> String {
    let mut enabled = Vec::new();

    if cfg!(feature = "upper") {
        enabled.push("upper");
    }

    if cfg!(feature = "fancy") {
        enabled.push("fancy");
    }

    if cfg!(feature = "testing") {
        enabled.push("testing");
    }

    enabled.join(" ")
}
