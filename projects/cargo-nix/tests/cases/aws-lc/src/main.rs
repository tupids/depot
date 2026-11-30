use aws_lc_rs::digest;

fn main() {
    let hash = digest::digest(&digest::SHA256, b"cargo-nix");

    println!("{:02x}", hash.as_ref()[0]);
}
