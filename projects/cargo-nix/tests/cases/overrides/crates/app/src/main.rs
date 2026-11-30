fn main() {
    println!("{} {}", dep::name(), dep::tag());
}

#[cfg(test)]
mod tests {
    // Set where the test runs, by the crates module's `run.env`, and read
    // when it runs rather than when it compiles.
    #[test]
    fn sees_its_run_environment() {
        assert_eq!(std::env::var("RUN_GREETING").as_deref(), Ok("hello"));
    }
}
