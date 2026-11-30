fn main() {
    #[cfg(target_feature = "neon")]
    println!("{} {}", atomic::name(), wide::name());

    #[cfg(not(target_feature = "neon"))]
    println!("{}", atomic::name());
}
