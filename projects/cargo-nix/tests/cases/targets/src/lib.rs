pub fn message() -> &'static str {
    "app"
}

#[cfg(test)]
mod tests {
    #[test]
    fn message_is_app() {
        assert_eq!(super::message(), "app");
    }
}
