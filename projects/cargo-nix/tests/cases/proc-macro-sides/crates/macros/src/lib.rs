use proc_macro::TokenStream;

/// The features of the shared build this proc-macro links.
#[proc_macro]
pub fn host_side(_input: TokenStream) -> TokenStream {
    format!("{:?}", shared::side()).parse().unwrap()
}
