fn main() {
    // What cargo tells the build script about the cfgs a profile changes.
    let debug_assertions = std::env::var("CARGO_CFG_DEBUG_ASSERTIONS").is_ok();
    let panic = std::env::var("CARGO_CFG_PANIC").unwrap_or_default();

    println!("cargo::rustc-env=SCRIPT_SAW=debug_assertions {debug_assertions} panic {panic}");
}
