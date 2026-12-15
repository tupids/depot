//! Checks the rules of a plan that fits the schema: that every reference
//! names something that exists, and that every value is of the type its
//! place takes.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use regex::Regex;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::Value;

use crate::Problem;
use crate::builtin::{
    ApprovalOutputs, ChangedOutputs, CoverageOutputs, EachOutputs, PlainEvent, PullRequestEvent,
    PushEvent, Reads, State, TagEvent,
};
use crate::expr::{Access, Expr, Permission, SecretPart, Special};
use crate::function::PerSystem;
use crate::plan::{
    Command, DispatchField, Job, Node, Plan, Project, Secret, Step, Steps, Together,
};
use crate::types::Type;

mod ty;
mod values;
mod walk;

use self::ty::*;
use self::values::*;
use self::walk::*;

/// A step as the steps next to it read it. A secret output is a `Ty::Secret`.
#[derive(PartialEq)]
struct Info {
    kind: Kind,
    out: BTreeMap<String, Ty>,
}

type Infos = BTreeMap<String, Info>;

/// The part of a step another one reads.
#[derive(Clone, Copy, PartialEq)]
enum What {
    /// The step whole, or the state it ended in.
    State,
    Log,
    Out,
}

#[derive(Clone)]
struct Read {
    /// The name the steps are read under, such as `steps` or `self`.
    binder: String,
    step: String,
    what: What,
    at: String,
}

#[derive(Default)]
pub(crate) struct Cx {
    pub(crate) problems: Vec<Problem>,
    /// Every read of a step so far, in the order they were found.
    reads: Vec<Read>,
    /// The steps each step of a job reads, by the JSON pointer of the step.
    pub(crate) needs: BTreeMap<String, BTreeSet<String>>,
    /// Every place a secret is put, in the order they were found.
    pub(crate) uses: Vec<Use>,
}

/// A secret put into a value at `at`.
#[derive(Clone, Debug)]
pub(crate) struct Use {
    pub(crate) at: String,
    pub(crate) source: Source,
}

#[derive(Clone, Debug)]
pub(crate) enum Source {
    /// A secret the project declares, by the name it gives it.
    Declared {
        name: String,
        scope: BTreeMap<Permission, Access>,
        part: Option<SecretPart>,
    },
    /// A secret output of a step, read through `binder`: `steps` for a step
    /// of the job, `self` for a command of the same `together`, and `prev`
    /// for the resource itself.
    Output {
        binder: String,
        step: String,
        field: String,
    },
}

impl Cx {
    fn wrong(&mut self, at: &str, message: impl Into<String>) {
        self.problems.push(Problem {
            pointer: at.to_owned(),
            message: message.into(),
            help: None,
            value: true,
        });
    }
}

/// The JSON pointer of a field of the part at `at`.
fn child(at: &str, name: &str) -> String {
    format!("{at}/{}", name.replace('~', "~0").replace('/', "~1"))
}

/// What a step can name that is not written next to it.
struct World<'p> {
    systems: &'p [String],
    secrets: BTreeMap<&'p str, &'p Secret>,
}

#[derive(Clone)]
enum Bound {
    Value(Ty),
    Steps(Rc<Infos>),
}

#[derive(Clone)]
struct Scope<'s> {
    names: BTreeMap<String, Bound>,
    /// True where a secret can be put in place of a value.
    secrets: bool,
    world: &'s World<'s>,
}

impl<'s> Scope<'s> {
    fn new(world: &'s World<'s>) -> Self {
        Scope {
            names: BTreeMap::new(),
            secrets: false,
            world,
        }
    }

    /// A function inside another of the same name is handed
    /// `<name>/<depth>`, which is how the nix library writes its references.
    fn bind(&self, name: &str, bound: Bound) -> (Self, String) {
        let nested = format!("{name}/");
        let depth = self
            .names
            .keys()
            .filter(|known| *known == name || known.starts_with(&nested))
            .count();
        let bound_as = match depth {
            0 => name.to_owned(),
            depth => format!("{name}/{depth}"),
        };

        let mut scope = self.clone();
        scope.names.insert(bound_as.clone(), bound);

        (scope, bound_as)
    }

    /// The scope inside a `map`, a `filter` or an arm of a `match`, which
    /// says itself what the value it hands over is called.
    fn naming(&self, name: &str, ty: Ty) -> Self {
        let mut scope = self.clone();
        scope.names.insert(name.to_owned(), Bound::Value(ty));

        scope
    }

    fn with_secrets(&self, secrets: bool) -> Self {
        Scope {
            secrets,
            ..self.clone()
        }
    }

    /// The step a path names, and what is left of the path. A step of a
    /// group has dots in its name, so the longest name that exists is it.
    fn step<'a>(&self, path: &'a [String]) -> Option<(&str, String, &Info, &'a [String])> {
        let (root, rest) = path.split_first()?;
        let (binder, Bound::Steps(infos)) = self.names.get_key_value(root)? else {
            return None;
        };

        (1..=rest.len()).rev().find_map(|length| {
            let name = rest[..length].join(".");
            let info = infos.get(&name)?;

            Some((binder.as_str(), name, info, &rest[length..]))
        })
    }
}

pub(crate) fn check(plan: &Plan) -> Cx {
    let mut cx = Cx::default();
    if plan.version != 3 {
        cx.wrong(
            "/version",
            format!("is {}, and this brawl reads version 3", plan.version),
        );
    }

    // A secret is used by the name its own project gives it.
    for (name, rules) in &plan.projects {
        let world = World {
            systems: &plan.systems,
            secrets: rules
                .0
                .secrets
                .iter()
                .map(|(name, secret)| (name.as_str(), secret))
                .collect(),
        };
        project(&mut cx, &child("/projects", name), &rules.0, &world);
    }

    cx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::EachResult;

    fn known(ty: &Ty) -> bool {
        match ty {
            Ty::Any => false,
            Ty::List(of) | Ty::Attrs(of) | Ty::Optional(of) | Ty::Secret(of) => known(of),
            Ty::Record(fields) => fields.values().all(|field| known(&field.ty)),
            _ => true,
        }
    }

    /// A type that is added to `builtin.rs` has to be one `Ty::from_schema`
    /// reads, or nothing that reads it is checked.
    #[test]
    fn every_type_brawl_hands_over_is_read() {
        let all = [
            Ty::of::<Reads>(),
            Ty::of::<ChangedOutputs>(),
            Ty::of::<CoverageOutputs>(),
            Ty::of::<ApprovalOutputs>(),
            Ty::of::<PullRequestEvent>(),
            Ty::of::<PushEvent>(),
            Ty::of::<TagEvent>(),
            Ty::of::<PlainEvent>(),
        ];

        for ty in &all {
            assert!(matches!(ty, Ty::Record(_)) && known(ty), "{ty:?}");
        }

        // A follower has an arm for each state, by the names read here.
        let Ty::Enum(mut states) = Ty::of::<State>() else {
            panic!("the states are an enum");
        };

        states.sort();
        assert_eq!(
            states,
            [
                "blocked", "expired", "failed", "pending", "running", "skipped", "success"
            ]
        );

        // What an element of an `each` returned is of a type nobody knows.
        let Ty::Record(mut result) = Ty::of::<EachResult>() else {
            panic!("the result of an element is a record");
        };

        assert_eq!(result.remove("out").map(|field| field.ty), Some(Ty::Any));
        assert!(known(&Ty::Record(result)));
        assert!(matches!(Ty::of::<EachOutputs>(), Ty::Record(_)));
    }
}
