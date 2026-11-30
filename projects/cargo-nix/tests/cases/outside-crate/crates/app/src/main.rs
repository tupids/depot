// The text lives outside this crate's directory.
const TEXT: &str = include_str!("../../../shared/text.txt");

fn main() {
    print!("{TEXT}");
}
