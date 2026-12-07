#![feature(prelude_import)]
extern crate std;
#[prelude_import]
use std::prelude::rust_2024::*;
//@ expand
//@ edition: 2024
fn main() { let _ = 3 * 3; }
