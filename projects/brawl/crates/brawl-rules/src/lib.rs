//! The plan brawl's nix library writes for a repository.
//!
//! [`plan`] is the format, as types. [`schema`] is the JSON Schema of those
//! types, which the nix library reads to write a plan that fits them.
//! [`read`] takes such a plan in, and checks what the schema cannot say:
//! that every reference names something that exists, and that every value
//! is of the type its place takes.
//!
//! # What the schema says to the nix library
//!
//! The nix library names nothing of the format. It makes everything a rule
//! is written with from the schema, which says so with these keywords:
//!
//! - `x-args`, on a field written as a function: the arguments it is
//!   handed, by name.
//! - `x-arg`, on a field written as a function of one value, as in
//!   `update = prev: …`: the name the plan has for the value, and what it
//!   is. A function inside another of the same name is handed `item/1`.
//! - `x-make`, on an argument: the parts whose kinds the argument has a
//!   function for, as in `step { … }`.
//! - `x-define`, on the same argument: the name of the function an author
//!   wraps one of their own in. A call then takes the `x-reserved` fields,
//!   such as `when`, and they are put on what the function returns.
//! - `x-params`, on a kind: the fields its function takes in order. The
//!   others are given by calling what it returns.
//! - `x-fn`, on a special value: the name of the function that makes one.
//!   A value only known once a job runs has it as a method, as in `a.eq b`.
//!   With `x-choices` the value has a field for each value it can hold, as
//!   in `a.is.b`.
//! - `x-arms`, next to `x-fn`: the function takes a function for each arm
//!   of a union, as in `state.match { success = out: out.url; }`. `of`
//!   takes the union, `arms` what the functions return, and `as` the name
//!   of what an arm holds.
//! - `x-items`, next to `x-fn`: the function takes one function of an
//!   element of a list, as in `list.map (item: item.name)`. `of` takes the
//!   list, `to` what the function returns, and `as` the name of the
//!   element. With `keeps` what is made has the elements of the list.
//!   The name under `as` is `name`, a slash and a number, here and in
//!   `x-arms`. A function inside another has a different number.
//! - `x-each`, on a kind: one is made for each entry of the maps `in`
//!   lists, as `secrets.github` is for the secret `github`. `name` takes
//!   the name of the entry and `rest` the fields the kind has no field
//!   for, as in `secrets.github { contents = "read"; }`. `choose` gives a
//!   field for each of a few values, as in `secrets.deploy.env`.
//! - `x-make-each`, on an argument: the parts whose `x-each` kinds the
//!   argument has one of for each entry.
//! - `x-groups`, on a map: what joins the name of a group and a name in
//!   it, so `migration = { apply = …; }` is the entry `migration.apply`.
//! - `x-scope`, on an object: a name that the paths of `x-declared` start
//!   with.
//! - `x-declared`, on an argument: the part of the rules it refers to, as
//!   a scope or `self` and then fields. With `x-item` the argument is an
//!   element of that list. With `x-union` it is a union with an arm for
//!   each value of the schema named there, one for each part if the part
//!   is several by name.
//! - `x-view`, on a field of a part: what a reference to the part shows of
//!   it. `flat` is what the field declares, `values` what the reference
//!   can hold, `item` its elements and `arms` its arms. `arm` names one
//!   declared arm next to the empty ones `with` lists.
//! - `x-fields`, on a part: the fields every reference to one has.
//! - `x-nix`, on a kind or a field: the value of nix's own that it holds,
//!   such as a reference or a derivation.
//! - `x-per-system`, on a map: an entry for each system. A function there
//!   is called once for each, and any other value is the entry of all.
//! - `x-named`, on a list: the field of each item that names it, so that a
//!   reference to the list reads an item by it. An item without one is
//!   not read.
//! - `x-systems`, on an object: the field that names the systems its own
//!   `x-per-system` maps have entries for, in place of those of the plan.
//!
//! The nix library also writes a field the schema fixes with `const`.

pub mod builtin;
mod check;
pub mod expr;
pub mod function;
pub mod plan;
#[cfg(test)]
mod tests;
pub mod types;

use schemars::Schema;
use schemars::generate::SchemaSettings;
use serde_json::Value;
use serde_path_to_error::Segment;

pub use crate::plan::Plan;

/// The JSON Schema of a plan, which the nix library reads.
pub fn schema() -> Schema {
    SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<Plan>()
}

/// Something wrong with a plan, and the JSON pointer of the part it is in.
#[derive(Debug)]
pub struct Problem {
    pub pointer: String,
    pub message: String,
}

impl Problem {
    /// The problem as a person reads it, with the place the part was
    /// written if the plan says. Nix knows the place of an attribute and of
    /// nothing smaller, so that is the place of the nearest part around it
    /// that has one.
    pub fn show(&self, plan: &Value) -> String {
        let name: Vec<String> = self
            .pointer
            .split('/')
            .skip(1)
            .map(|part| part.replace("~1", "/").replace("~0", "~"))
            .collect();
        let mut pointer = self.pointer.as_str();
        let place = loop {
            if let Some(place) = plan["sources"][pointer].as_str() {
                break format!("\n  at {place}");
            }

            match pointer.rfind('/') {
                Some(end) => pointer = &pointer[..end],
                None => break String::new(),
            }
        };

        format!("`{}` {}{place}", name.join("."), self.message)
    }
}

/// Reads a plan, and checks that its rules are right.
pub fn read(plan: &Value) -> Result<Plan, Vec<Problem>> {
    let read: Plan = serde_path_to_error::deserialize(plan).map_err(|error| {
        let pointer = error
            .path()
            .iter()
            .filter_map(|segment| match segment {
                Segment::Map { key } => Some(key.replace('~', "~0").replace('/', "~1")),
                Segment::Seq { index } => Some(index.to_string()),
                Segment::Enum { .. } | Segment::Unknown => None,
            })
            .map(|part| format!("/{part}"))
            .collect();

        vec![Problem {
            pointer,
            message: format!("does not fit the schema: {}", error.into_inner()),
        }]
    })?;

    let problems = check::check(&read);
    if problems.is_empty() {
        Ok(read)
    } else {
        Err(problems)
    }
}
