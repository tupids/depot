fn main() {
    println!(
        "{} {} {}",
        app::configured(),
        app::greeting(),
        app::sum(1, 2, 3)
    );
}
