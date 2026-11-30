fn main() {
    #[cfg(feature = "fast")]
    println!("helper extra {}", helper::extra());

    #[cfg(not(feature = "fast"))]
    println!("no helper");
}
