fn main() {
    let mut buffer = itoa::Buffer::new();

    println!(
        "{} {} {}",
        dep::name(),
        buffer.format(env!("HELPER").parse::<u32>().unwrap()),
        env!("SCRIPT_SAW")
    );
}
