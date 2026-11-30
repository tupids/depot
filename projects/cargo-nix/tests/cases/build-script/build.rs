use std::path::Path;

fn main() {
    let out_dir = std::env::var("OUT_DIR").unwrap();
    let target = std::env::var("TARGET").unwrap();
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
    let loud = std::env::var("CARGO_FEATURE_LOUD").is_ok();

    std::fs::write(
        Path::new(&out_dir).join("generated.rs"),
        format!("pub const TARGET: &str = {target:?};\npub const OS: &str = {os:?};\npub const LOUD: bool = {loud};\npub const SOURCE: &str = file!();\n"),
    )
    .unwrap();

    println!("cargo::rustc-check-cfg=cfg(probe_built)");
    println!("cargo::rustc-cfg=probe_built");
    println!("cargo::rustc-env=PROBE_ENV=from-build-script");
}
