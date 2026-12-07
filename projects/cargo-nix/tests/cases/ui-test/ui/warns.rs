// Passes with a warning, which is annotated.
fn main() {
    let unused = shapes::double(2); //~ WARN unused variable
}
