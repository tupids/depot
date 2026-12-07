use std::collections::BTreeMap;

// A BTreeMap compiles std's generic code into this crate, which carries the
// paths of std's source.
fn main() {
    let answers = BTreeMap::from([(app::answer(), app::built_for())]);
    for (answer, target) in answers {
        println!("{answer} {target}");
    }
}
