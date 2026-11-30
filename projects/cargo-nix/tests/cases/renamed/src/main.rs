fn main() {
    let new = {
        cfg_if::cfg_if! {
            if #[cfg(unix)] { "new" } else { "other" }
        }
    };
    let old = {
        old_cfg_if::cfg_if! {
            if #[cfg(unix)] { "old" } else { "other" }
        }
    };

    println!("{new} {old}");
}
