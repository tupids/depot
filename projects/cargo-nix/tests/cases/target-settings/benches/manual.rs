// A bench without libtest, as criterion benches are. It is a plain program.
fn main() {
    assert_eq!(app::answer(), 42);
    println!("manual bench ran");
}
