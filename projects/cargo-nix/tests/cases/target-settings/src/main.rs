fn main() {
    println!("{}", app::answer());
}

#[cfg(test)]
mod tests {
    #[test]
    fn fails() {
        panic!("tool's tests are switched off");
    }
}
