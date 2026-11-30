// A test without libtest. It passes by returning from main.
fn main() {
    assert_eq!(app::answer(), 42);
    println!("plain test ran");
}
