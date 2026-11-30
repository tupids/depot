/// The features this crate was compiled with.
pub fn features() -> String {
    let mut on = Vec::new();
    if cfg!(feature = "a") {
        on.push("a");
    }
    if cfg!(feature = "b") {
        on.push("b");
    }
    if cfg!(feature = "c") {
        on.push("c");
    }
    if cfg!(feature = "d") {
        on.push("d");
    }
    on.join(" ")
}
