fn main() {
    println!("cargo:rustc-env=BUILD_FEATURES={}", shared::features());
}
