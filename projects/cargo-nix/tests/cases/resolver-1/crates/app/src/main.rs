fn main() {
    println!("{} | {}", shared::features(), env!("BUILD_FEATURES"));
}
