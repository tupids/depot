// Fails to compile, as its error annotations say. The help may go unannotated.
fn main() {
    let number: u32 = "two"; //~ E0308

    //~v ERROR: /cannot find value `\w+`/
    missing;
}
