fn main() {
    // The major version of the OpenSSL the crate links.
    println!("{}", openssl::version::version().split('.').next().unwrap());
}
