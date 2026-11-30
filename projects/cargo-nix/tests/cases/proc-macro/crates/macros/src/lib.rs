use proc_macro::TokenStream;

/// A doctest of a proc-macro uses the macro from a program of its own.
///
/// ```
/// assert_eq!(macros::answer!(), 42);
/// ```
#[proc_macro]
pub fn answer(_input: TokenStream) -> TokenStream {
    "42u64".parse().unwrap()
}

// A proc-macro's own unit tests still name the `proc_macro` crate.
#[cfg(test)]
mod tests {
    #[test]
    fn token_streams_exist() {
        let _ = std::any::type_name::<proc_macro::TokenStream>();
    }
}
