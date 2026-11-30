fn main() {
    println!("cargo::rustc-env=HELPER={}", helper::value());

    // What cargo tells a build script about the profile.
    let profile = std::env::var("PROFILE").unwrap();
    let opt_level = std::env::var("OPT_LEVEL").unwrap();
    let debug = std::env::var("DEBUG").unwrap();

    println!("cargo::rustc-env=SCRIPT_SAW={profile} {opt_level} {debug}");
}
