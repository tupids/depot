fn main() {
    println!("cargo::rustc-cdylib-link-arg=-Wl,-soname,libcustom.so");
}
