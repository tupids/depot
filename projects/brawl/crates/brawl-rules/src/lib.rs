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
mod fit;
pub mod function;
pub mod graph;
mod lower;
pub mod plan;
#[cfg(test)]
mod tests;
pub mod types;

use schemars::Schema;
use schemars::generate::SchemaSettings;
use serde::Deserialize;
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
    /// A fix to suggest, such as the name closest to a misspelt one.
    pub help: Option<String>,
    /// True if the part's value is wrong, and false if its name is.
    pub value: bool,
}

impl Problem {
    /// The problem as a person reads it, with the place the part was
    /// written if the plan says. Nix knows the place of an attribute and of
    /// nothing smaller, so that is the place of the nearest part around it
    /// that has one.
    pub fn show(&self, plan: &Value) -> String {
        let place = self
            .place(plan)
            .map(|(place, _)| format!("\n  at {}:{}:{}", place.file, place.line, place.column))
            .unwrap_or_default();

        let help = self
            .help
            .as_ref()
            .map(|help| format!("\n  help: {help}"))
            .unwrap_or_default();

        format!("{}{place}{help}", self.title())
    }

    /// The part as an author names it, and what is wrong with it.
    pub fn title(&self) -> String {
        let name: Vec<String> = self.names().iter().map(|name| attribute(name)).collect();

        format!("`{}`: {}", name.join("."), self.message)
    }

    /// The problem named by the field it is in, for when the place it was written is shown too.
    pub fn short(&self) -> String {
        let names = self.names();
        if names.is_empty() {
            return self.message.clone();
        }

        // An item of a list is named from the field the list is in, such as `args.2.1`.
        let items = names
            .iter()
            .rev()
            .take_while(|name| name.chars().all(|c| c.is_ascii_digit()))
            .count();
        let from = names.len().saturating_sub(items + 1);
        let at = names[from..]
            .iter()
            .map(|name| attribute(name))
            .collect::<Vec<_>>()
            .join(".");

        format!("`{at}`: {}", self.message)
    }

    /// The project, job and step the part is in, as far as it is in one.
    pub fn context(&self) -> Option<String> {
        let names = self.names();
        let parts: Vec<String> = names
            .chunks(2)
            .zip([("projects", "project"), ("jobs", "job"), ("steps", "step")])
            .map_while(|(pair, (field, label))| match pair {
                [found, name] if found == field => Some(format!("{label} `{name}`")),
                _ => None,
            })
            .collect();

        (!parts.is_empty()).then(|| format!("in {}", parts.join(", ")))
    }

    /// The names from the plan's root to the part.
    pub fn names(&self) -> Vec<String> {
        self.pointer
            .split('/')
            .skip(1)
            .map(|part| part.replace("~1", "/").replace("~0", "~"))
            .collect()
    }

    /// The place the part, or the nearest part around it that nix knows the place of, was
    /// written at, and the name of that part as nix writes it.
    pub fn place(&self, plan: &Value) -> Option<(plan::Place, String)> {
        self.places(plan).into_iter().next().map(|placed| {
            (
                placed.place,
                placed
                    .names
                    .last()
                    .map(|name| attribute(name))
                    .unwrap_or_default(),
            )
        })
    }

    /// The place of the part, then that of each part around it written in another file than
    /// the one before. A helper that makes a step in its own file is followed this way to where
    /// it was called.
    pub fn places(&self, plan: &Value) -> Vec<Placed> {
        let names = self.names();
        let mut found: Vec<Placed> = Vec::new();
        let mut pointer = self.pointer.as_str();
        let mut depth = names.len();
        while !pointer.is_empty() {
            if let Ok(place) = plan::Place::deserialize(&plan["sources"][pointer])
                && found
                    .last()
                    .is_none_or(|last| last.place.file != place.file)
            {
                found.push(Placed {
                    place,
                    names: names[..depth].to_vec(),
                });
            }

            pointer = pointer.rsplit_once('/').map_or("", |(around, _)| around);
            depth -= 1;
        }

        found
    }
}

/// A place nix knows, and the names of the part of the rules written there.
pub struct Placed {
    pub place: plan::Place,
    /// The names from the top of the rules to the part, such as `projects`, `/`, `jobs`.
    pub names: Vec<String>,
}

impl Placed {
    /// The label of the part: the project, job or step the problem is declared inside, or a field
    /// the problem's part is used in.
    pub fn role(&self) -> String {
        self.inside().map_or_else(
            || "used here".to_owned(),
            |kind| format!("declared inside {kind}"),
        )
    }

    /// The kind of part, project, job or step, when the part is one, and nothing when it is a
    /// field used inside one.
    pub fn inside(&self) -> Option<&'static str> {
        let names = &self.names;
        let kinds = [("projects", "project"), ("jobs", "job"), ("steps", "step")];
        kinds.iter().enumerate().find_map(|(count, (field, kind))| {
            let length = 2 * (count + 1);
            (names.len() == length && names[length - 2] == *field).then_some(*kind)
        })
    }
}

/// Reads the rules nix writes, checks them, and makes the step graph of them.
pub fn plan(rules: &Value) -> Result<graph::Graph, Vec<Problem>> {
    let (read, cx) = checked(rules)?;

    Ok(lower::lower(rules, &read, &cx))
}

/// Reads a plan, and checks that its rules are right.
pub fn read(plan: &Value) -> Result<Plan, Vec<Problem>> {
    checked(plan).map(|(read, _)| read)
}

/// A name as nix writes it in a path, quoted unless it is an identifier. A number is left bare,
/// since it is most often the place of an element in a list.
pub fn attribute(name: &str) -> String {
    let mut chars = name.chars();
    let bare = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '\'' | '-'));
    if bare || (!name.is_empty() && name.chars().all(|c| c.is_ascii_digit())) {
        return name.to_owned();
    }

    let escaped = name
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace("${", "\\${");

    format!("\"{escaped}\"")
}

fn pointer_of(path: &serde_path_to_error::Path) -> String {
    path.iter()
        .filter_map(|segment| match segment {
            Segment::Map { key } => Some(key.replace('~', "~0").replace('/', "~1")),
            Segment::Seq { index } => Some(index.to_string()),
            // The variant of an enum written as a map is the key of that map, such as `$secret`.
            Segment::Enum { variant } => Some(variant.replace('~', "~0").replace('/', "~1")),
            Segment::Unknown => None,
        })
        .map(|part| format!("/{part}"))
        .collect()
}

fn checked(plan: &Value) -> Result<(Plan, check::Cx), Vec<Problem>> {
    let unfit = fit::problems(plan);
    if !unfit.is_empty() {
        return Err(unfit);
    }

    // The schema says what fits, so this only fails where a reader and its schema disagree.
    let read: Plan = serde_path_to_error::deserialize(plan).map_err(|error| {
        vec![Problem {
            pointer: pointer_of(error.path()),
            message: format!("is not read as the schema says: {}", error.into_inner()),
            help: None,
            value: true,
        }]
    })?;

    let mut cx = check::check(&read);
    if cx.problems.is_empty() {
        Ok((read, cx))
    } else {
        Err(std::mem::take(&mut cx.problems))
    }
}
