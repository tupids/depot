fn main() {
    // `cargo::metadata` from a dependency with `links = "demo"`.
    let answer = std::env::var("DEP_DEMO_ANSWER").unwrap();

    println!("cargo::rustc-env=ANSWER={answer}");
}
