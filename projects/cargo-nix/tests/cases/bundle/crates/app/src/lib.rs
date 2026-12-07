/// ```
/// assert_eq!(app::answer(), 42);
/// ```
pub fn answer() -> u32 {
    macros::answer!()
}

pub fn built_for() -> &'static str {
    env!("BUILT_FOR")
}

#[cfg(test)]
mod tests {
    #[test]
    fn answer_is_42() {
        assert_eq!(super::answer(), 42);
    }
}
