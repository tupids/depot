pub fn double(value: u32) -> u32 {
    value * 2
}

#[macro_export]
macro_rules! square {
    ($value:expr) => {
        $value * $value
    };
}
