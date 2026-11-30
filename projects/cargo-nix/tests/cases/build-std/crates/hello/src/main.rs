fn main() {
    let words: Vec<String> = ["built", "with", "its", "own", "std"]
        .iter()
        .map(|word| word.to_string())
        .collect();
    println!("{}", words.join(" "));
}
