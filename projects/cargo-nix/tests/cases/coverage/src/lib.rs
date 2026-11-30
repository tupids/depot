// The unstable attribute that `coverage(off)` needs, only where it exists.
#![cfg_attr(coverage_nightly, feature(coverage_attribute))]

mod ignored;

/// Only this doctest calls it.
///
/// ```
/// assert_eq!(app::documented(), 3);
/// ```
pub fn documented() -> u32 {
    3
}

pub fn hit() -> u32 {
    1
}

/// Only the integration test calls it.
pub fn integrated() -> u32 {
    4
}

/// Nothing calls it.
pub fn missed() -> u32 {
    2
}

/// Left out of coverage builds entirely.
#[cfg(not(coverage))]
pub fn excluded() -> u32 {
    9
}

/// Compiled, but left out of the report.
#[cfg_attr(coverage_nightly, coverage(off))]
pub fn switched_off() -> u32 {
    8
}

pub use ignored::ignored;

pub fn formatted() -> String {
    itoa::Buffer::new().format(5).to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn hits() {
        assert_eq!(super::hit(), 1);
        assert_eq!(super::formatted(), "5");
        assert_eq!(super::switched_off(), 8);
        assert_eq!(super::ignored(), 6);
    }
}
