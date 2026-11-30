pub fn answer() -> u32 {
    42
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes() {
        assert_eq!(super::answer(), 42);
    }

    // Fails on purpose, so the report has a failure to show.
    #[test]
    fn fails() {
        assert_eq!(super::answer(), 0);
    }
}
