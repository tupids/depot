fn main() {
    println!("cargo::rustc-check-cfg=cfg(shown_built)");
    println!("cargo::rustc-cfg=shown_built");
    println!("cargo::rustc-env=SHOWN_ENV=from-build-script");
}
