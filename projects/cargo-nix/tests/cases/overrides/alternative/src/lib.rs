// Another source for dep, which an override puts in place of the real one.
pub fn name() -> &'static str {
    "alternative"
}

pub fn tag() -> &'static str {
    "from-src"
}
