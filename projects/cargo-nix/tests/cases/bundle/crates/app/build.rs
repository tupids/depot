fn main() {
    let target = std::env::var("TARGET").unwrap();

    println!("cargo::rustc-env=BUILT_FOR={target}");
}
