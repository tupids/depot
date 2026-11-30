fn main() {
    // The target's rustflags, separated by the unit separator.
    let flags = std::env::var("CARGO_ENCODED_RUSTFLAGS").unwrap();

    println!(
        "cargo::rustc-env=FLAGS={}",
        flags.split('\x1f').collect::<Vec<_>>().join("|")
    );
}
