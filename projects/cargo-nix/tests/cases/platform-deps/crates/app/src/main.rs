fn main() {
    #[cfg(target_arch = "aarch64")]
    println!("{}", arm::name());

    #[cfg(not(target_arch = "aarch64"))]
    println!("other");
}
