// `unsafe extern` blocks are required from the 2024 edition on, so this only
// compiles with the edition passed to rustc.
unsafe extern "C" {
    safe fn abs(value: i32) -> i32;
}

fn main() {
    println!("{}", abs(-3));
}
