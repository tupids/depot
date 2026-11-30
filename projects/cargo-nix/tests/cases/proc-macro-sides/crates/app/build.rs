fn main() {
    // A proc-macro expanded inside a build script, itself built for the host.
    let host_side = macros::host_side!();

    println!("cargo::rustc-env=BUILD_SCRIPT_SAW={host_side}");
}
