/// Three arguments, one more than strict-clippy.toml allows.
pub fn sum(a: u32, b: u32, c: u32) -> u32 {
    a + b + c
}

pub fn configured() -> bool {
    cfg!(from_config)
}

pub fn greeting() -> &'static str {
    env!("GREETING")
}
