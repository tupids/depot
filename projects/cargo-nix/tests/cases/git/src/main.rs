#[derive(Debug, thiserror::Error)]
#[error("failed with {0}")]
struct Failure(u32);

fn main() {
    let mut integer = itoa::Buffer::new();
    let mut float = ryu::Buffer::new();

    println!("{} {} {}", Failure(7), integer.format(8), float.format(0.5));
}
