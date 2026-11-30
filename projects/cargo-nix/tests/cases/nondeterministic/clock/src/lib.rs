use proc_macro::TokenStream;

/// Expands to the time it ran, so every compile of its caller differs.
#[proc_macro]
pub fn now(_input: TokenStream) -> TokenStream {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();

    format!("{nanos}u128").parse().unwrap()
}
