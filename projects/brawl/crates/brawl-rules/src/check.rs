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
use crate::expr::{Expr, SecretPart, Special};
use crate::function::PerSystem;
use crate::plan::{
    Command, DispatchField, Job, Node, Plan, Project, Secret, Step, Steps, Together,
};
use crate::types::Type;

#[derive(Clone, Debug, PartialEq)]
enum Ty {
    String,
    Int,
    Number,
    Bool,
    Path,
    Enum(Vec<String>),
    List(Box<Ty>),
    Attrs(Box<Ty>),
    /// The union of `none` and `some`.
    Optional(Box<Ty>),
    Record(BTreeMap<String, Field>),
    Union(BTreeMap<String, Ty>),
    Secret(Box<Ty>),
    /// A step, as another step mentions it whole.
    Node(Kind),
    /// A value that text can be made of, as an argument of a program is.
    Plain,
    /// A type that is not known. It fits everywhere, so that one mistake
    /// is reported once.
    Any,
}

#[derive(Clone, Debug, PartialEq)]
struct Field {
    ty: Ty,
    required: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Step,
    Resource,
    Together,
    Changed,
    Coverage,
    Approval,
    Each,
    Follow,
    /// A command of a `together`, which only the commands after it read.
    Command,
}

impl Kind {
    fn of(node: &Node) -> Kind {
        match node {
            Node::Step(_) => Kind::Step,
            Node::Resource(_) => Kind::Resource,
            Node::Together(_) => Kind::Together,
            Node::Changed(_) => Kind::Changed,
            Node::Coverage(_) => Kind::Coverage,
            Node::Approval(_) => Kind::Approval,
            Node::Each(_) => Kind::Each,
            Node::Follow(_) => Kind::Follow,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Step => "a `step`",
            Kind::Resource => "a `resource`",
            Kind::Together => "a `together`",
            Kind::Command => "a command",
            Kind::Changed => "a `changed`",
            Kind::Coverage => "a `coverage`",
            Kind::Approval => "an `approval`",
            Kind::Each => "an `each`",
            Kind::Follow => "a `follow`",
        }
    }
}

impl Ty {
    fn list(of: Ty) -> Ty {
        Ty::List(Box::new(of))
    }

    fn attrs(of: Ty) -> Ty {
        Ty::Attrs(Box::new(of))
    }

    fn secret(of: Ty) -> Ty {
        Ty::Secret(Box::new(of))
    }

    fn optional(of: Ty) -> Ty {
        match of {
            Ty::Optional(_) | Ty::Any => of,
            of => Ty::Optional(Box::new(of)),
        }
    }

    fn record(fields: impl IntoIterator<Item = (String, Ty)>) -> Ty {
        Ty::Record(
            fields
                .into_iter()
                .map(|(name, ty)| (name, Field { ty, required: true }))
                .collect(),
        )
    }

    fn holds_secret(&self) -> bool {
        match self {
            Ty::Secret(_) => true,
            Ty::List(of) | Ty::Attrs(of) | Ty::Optional(of) => of.holds_secret(),
            Ty::Record(fields) => fields.values().any(|field| field.ty.holds_secret()),
            Ty::Union(arms) => arms.values().any(Ty::holds_secret),
            _ => false,
        }
    }

    /// The type without `optional` around it.
    fn inner(&self) -> &Ty {
        match self {
            Ty::Optional(of) => of,
            other => other,
        }
    }

    /// Read from the JSON Schema of a Rust type, so that the types in
    /// `builtin.rs` are the ones a plan is checked against.
    fn of<T: JsonSchema>() -> Ty {
        let schema = SchemaSettings::draft2020_12()
            .into_generator()
            .into_root_schema_for::<T>()
            .to_value();

        Ty::from_schema(&schema, &schema["$defs"])
    }

    fn from_schema(schema: &Value, defs: &Value) -> Ty {
        let read = |schema: &Value| Ty::from_schema(schema, defs);
        if let Some(name) = schema["$ref"]
            .as_str()
            .and_then(|name| name.strip_prefix("#/$defs/"))
        {
            return read(&defs[name]);
        }

        // schemars writes `Option<T>` as `T` or null.
        if let Some([of, null]) = schema["anyOf"].as_array().map(Vec::as_slice)
            && null["type"] == "null"
        {
            return Ty::optional(read(of));
        }

        // schemars lists the values of an enum under `enum`. A variant
        // with a doc comment is a kind of its own, with its value as `const`.
        let values = |schema: &Value| match (&schema["enum"], &schema["const"]) {
            (Value::Array(values), _) => Some(values.clone()),
            (_, value @ Value::String(_)) => Some(vec![value.clone()]),
            _ => None,
        };
        let kinds = schema["oneOf"].as_array().and_then(|kinds| {
            let all: Option<Vec<_>> = kinds.iter().map(values).collect();

            Some(all?.concat())
        });
        if let Some(values) = values(schema).or(kinds) {
            return Ty::Enum(
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            );
        }

        match schema["type"].as_str() {
            Some("integer") => Ty::Int,
            Some("number") => Ty::Number,
            Some("boolean") => Ty::Bool,
            Some("string") => Ty::String,
            Some("array") => Ty::list(read(&schema["items"])),
            Some("object") => {
                let required = schema["required"].as_array();

                Ty::Record(
                    schema["properties"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(name, field)| {
                            let field = Field {
                                ty: read(field),
                                required: required.is_some_and(|required| {
                                    required.contains(&Value::from(name.as_str()))
                                }),
                            };

                            (name.clone(), field)
                        })
                        .collect(),
                )
            }
            _ => Ty::Any,
        }
    }

    fn declared(ty: &Type) -> Ty {
        match ty {
            Type::String => Ty::String,
            Type::Int => Ty::Int,
            Type::Number => Ty::Number,
            Type::Bool => Ty::Bool,
            Type::Path => Ty::Path,
            Type::Enum { values } => Ty::Enum(values.clone()),
            Type::List { of } => Ty::list(Ty::declared(of)),
            Type::Attrs { of } => Ty::attrs(Ty::declared(of)),
            Type::Optional { of } => Ty::optional(Ty::declared(of)),
            Type::Record { fields } => Ty::Record(
                fields
                    .iter()
                    .map(|(name, ty)| {
                        let field = Field {
                            ty: Ty::declared(ty),
                            required: !matches!(ty, Type::Optional { .. }),
                        };

                        (name.clone(), field)
                    })
                    .collect(),
            ),
            Type::Union { arms } => Ty::Union(
                arms.iter()
                    .map(|(name, ty)| (name.clone(), Ty::declared(ty)))
                    .collect(),
            ),
        }
    }

    /// The arms a `match` on a value of this type can have.
    fn arms(&self) -> Option<BTreeMap<String, Ty>> {
        let nothing = || Ty::Record(BTreeMap::new());

        match self {
            Ty::Union(arms) => Some(arms.clone()),
            Ty::Optional(of) => Some(
                [
                    ("none".to_owned(), nothing()),
                    ("some".to_owned(), of.as_ref().clone()),
                ]
                .into(),
            ),
            Ty::Enum(values) => Some(
                values
                    .iter()
                    .map(|value| (value.clone(), nothing()))
                    .collect(),
            ),
            _ => None,
        }
    }

    /// `secrets` is true where a secret can stand in for a value, which is
    /// in the `args` and `env` of a step.
    fn takes(&self, have: &Ty, secrets: bool) -> bool {
        match (self, have) {
            (Ty::Any, _) | (_, Ty::Any) => true,
            (Ty::Secret(want), Ty::Secret(have)) => want.takes(have, secrets),
            (want, Ty::Secret(have)) => secrets && want.takes(have, secrets),
            (Ty::Secret(_), _) => false,
            (Ty::Plain, Ty::Optional(have)) => self.takes(have, secrets),
            (Ty::Plain, have) => have.is_text(),
            (Ty::Optional(want), have) => want.takes(have.inner(), secrets),
            (_, Ty::Optional(_)) => false,
            (Ty::String, Ty::String | Ty::Enum(_)) => true,
            (Ty::Path, Ty::Path | Ty::String | Ty::Enum(_)) => true,
            (Ty::Number, Ty::Number | Ty::Int) => true,
            (Ty::Int, Ty::Int) | (Ty::Bool, Ty::Bool) => true,
            (Ty::Enum(want), Ty::Enum(have)) => have.iter().all(|value| want.contains(value)),
            (Ty::List(want), Ty::List(have)) => want.takes(have, secrets),
            (Ty::Attrs(want), Ty::Attrs(have)) => want.takes(have, secrets),
            (Ty::Attrs(want), Ty::Record(have)) => {
                have.values().all(|field| want.takes(&field.ty, secrets))
            }
            (Ty::Record(want), Ty::Record(have)) => {
                have.iter().all(|(name, given)| {
                    want.get(name)
                        .is_some_and(|field| field.ty.takes(&given.ty, secrets))
                }) && want
                    .iter()
                    .all(|(name, field)| !field.required || have.contains_key(name))
            }
            (Ty::Union(want), Ty::Union(have)) => have
                .iter()
                .all(|(name, given)| want.get(name).is_some_and(|arm| arm.takes(given, secrets))),
            _ => false,
        }
    }

    fn is_text(&self) -> bool {
        matches!(
            self.inner(),
            Ty::String | Ty::Int | Ty::Number | Ty::Bool | Ty::Path | Ty::Enum(_) | Ty::Any
        )
    }

    fn label(&self) -> String {
        match self {
            Ty::String => "string".to_owned(),
            Ty::Int => "int".to_owned(),
            Ty::Number => "number".to_owned(),
            Ty::Bool => "bool".to_owned(),
            Ty::Path => "path".to_owned(),
            Ty::Enum(values) => format!("one of {}", values.join(", ")),
            Ty::List(of) => format!("a list of {}", of.label()),
            Ty::Attrs(of) => format!("a set of {}", of.label()),
            Ty::Optional(of) => format!("{} or nothing", of.label()),
            Ty::Record(_) => "a set".to_owned(),
            Ty::Union(arms) => format!(
                "a union of {}",
                arms.keys().cloned().collect::<Vec<_>>().join(", ")
            ),
            Ty::Secret(_) => "a secret".to_owned(),
            Ty::Node(_) => "a step".to_owned(),
            Ty::Plain => "text, a number or a bool".to_owned(),
            Ty::Any => "a value".to_owned(),
        }
    }
}

/// A regular expression that has to match a whole string.
fn pattern(pattern: &str) -> Result<Regex, regex::Error> {
    Regex::new(&format!("^(?:{pattern})$"))
}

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
struct Cx {
    problems: Vec<Problem>,
    /// Every read of a step so far, in the order they were found.
    reads: Vec<Read>,
}

impl Cx {
    fn wrong(&mut self, at: &str, message: impl Into<String>) {
        self.problems.push(Problem {
            pointer: at.to_owned(),
            message: message.into(),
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

pub(crate) fn check(plan: &Plan) -> Vec<Problem> {
    let mut cx = Cx::default();
    if plan.version != 3 {
        cx.wrong(
            "/version",
            format!("is {}, and this brawl reads version 3", plan.version),
        );
    }

    let mut world = World {
        systems: &plan.systems,
        secrets: BTreeMap::new(),
    };

    // A secret is used by its name, whichever project declares it.
    for (project, rules) in &plan.projects {
        for (name, secret) in &rules.0.secrets {
            if world.secrets.insert(name, secret).is_some() {
                let at = child(&child(&child("/projects", project), "secrets"), name);
                cx.wrong(&at, "is declared by another project too");
            }
        }
    }

    for (name, rules) in &plan.projects {
        project(&mut cx, &child("/projects", name), &rules.0, &world);
    }

    cx.problems
}

fn project(cx: &mut Cx, at: &str, project: &Project, world: &World) {
    for (name, rules) in &project.jobs {
        job(cx, &child(&child(at, "jobs"), name), rules, world);
    }

    if let Some(coverage) = &project.coverage {
        let at = child(&child(at, "coverage"), "reports");
        for (name, report) in &coverage.reports {
            let want = match report {
                Expr::List(_) => Ty::list(Ty::Path),
                _ => Ty::Path,
            };

            value(cx, &child(&at, name), report, &Scope::new(world), &want);
        }
    }
}

/// Checks the regular expressions a trigger filters names with.
fn patterns(cx: &mut Cx, at: &str, written: &[String]) {
    for (index, one) in written.iter().enumerate() {
        if let Err(error) = pattern(one) {
            cx.wrong(
                &child(at, &index.to_string()),
                format!("is not a regular expression: {error}"),
            );
        }
    }
}

fn job(cx: &mut Cx, at: &str, job: &Job, world: &World) {
    let on = &job.on;
    let at_on = child(at, "on");
    let mut events = Vec::new();

    if let Some(trigger) = &on.pull_request {
        patterns(
            cx,
            &child(&child(&at_on, "pullRequest"), "into"),
            &trigger.into,
        );
        events.push(Ty::of::<PullRequestEvent>());
    }

    if let Some(trigger) = &on.push {
        patterns(
            cx,
            &child(&child(&at_on, "push"), "branches"),
            &trigger.branches,
        );
        events.push(Ty::of::<PushEvent>());
    }

    if let Some(trigger) = &on.tag {
        patterns(cx, &child(&child(&at_on, "tag"), "names"), &trigger.names);
        events.push(Ty::of::<TagEvent>());
    }

    if on.schedule.is_some() {
        events.push(Ty::of::<PlainEvent>());
    }

    if let Some(trigger) = &on.dispatch {
        let at = child(&child(&at_on, "dispatch"), "fields");
        let mut event = Ty::of::<PlainEvent>();
        if let Ty::Record(known) = &mut event {
            for (name, field) in &trigger.fields {
                let at = child(&at, name);
                dispatch_field(cx, &at, field, world);

                let ty = Ty::declared(field.r#type());
                let field = Field {
                    required: !matches!(ty, Ty::Optional(_)),
                    ty,
                };

                if known.insert(name.clone(), field).is_some() {
                    cx.wrong(
                        &at,
                        "is a field every event has, so no field can be called this",
                    );
                }
            }
        }

        events.push(event);
    }

    match events.len() {
        0 => cx.wrong(&at_on, "has no trigger, so nothing starts the job"),
        1 => {}
        count => cx.wrong(
            &at_on,
            format!("has {count} triggers, and a job has exactly one"),
        ),
    }

    if on.pull_request.is_none() {
        if !job.require.0.is_empty() {
            cx.wrong(
                &child(at, "require"),
                "is the gate of a pull request, and no pull request starts this job",
            );
        }

        if !job.bypass.is_empty() {
            cx.wrong(
                &child(at, "bypass"),
                "is the gate of a pull request, and no pull request starts this job",
            );
        }
    }

    let event = events.pop().unwrap_or(Ty::Any);
    let scope = Scope::new(world);
    let (scope, _) = scope.bind("event", Bound::Value(event));
    let found = infos(&job.steps.0, &scope, "steps");
    let (scope, binder) = scope.bind("steps", Bound::Steps(found));

    steps(
        cx,
        &child(at, "steps"),
        &job.steps.0,
        &scope,
        &binder,
        Place::Job,
    );

    for (index, held) in job.require.0.iter().enumerate() {
        let at = child(&child(at, "require"), &index.to_string());
        cond(cx, &at, held, &scope);
    }
}

fn dispatch_field(cx: &mut Cx, at: &str, field: &DispatchField, world: &World) {
    let DispatchField::Shown(shown) = field else {
        return;
    };

    let ty = Ty::declared(&shown.r#type);
    if let Some(default) = &shown.default {
        value(cx, &child(at, "default"), default, &Scope::new(world), &ty);
    }

    let Some(written) = &shown.pattern else {
        return;
    };

    let at_pattern = child(at, "pattern");
    if !matches!(ty.inner(), Ty::String) {
        cx.wrong(
            &at_pattern,
            format!("is matched against text, and the field is {}", ty.label()),
        );
    }

    match pattern(written) {
        Ok(pattern) => {
            if let Some(Expr::String(default)) = &shown.default
                && !pattern.is_match(default)
            {
                cx.wrong(
                    &child(at, "default"),
                    format!("is `{default}`, which does not match `{written}`"),
                );
            }
        }
        Err(error) => cx.wrong(&at_pattern, format!("is not a regular expression: {error}")),
    }
}

fn declared(types: &BTreeMap<String, Type>) -> impl Iterator<Item = (String, Ty)> + '_ {
    types
        .iter()
        .map(|(name, ty)| (name.clone(), Ty::declared(ty)))
}

/// The fields of a value brawl makes itself.
fn made<T: JsonSchema>() -> BTreeMap<String, Ty> {
    match Ty::of::<T>() {
        Ty::Record(fields) => fields
            .into_iter()
            .map(|(name, field)| (name, field.ty))
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// A step can read one that is written after it, so this is found before
/// any step is checked. An output of a `together` can be one of a step next
/// to it, so the steps are read again until nothing changes.
fn infos(steps: &Steps, scope: &Scope, name: &str) -> Rc<Infos> {
    let mut found = Rc::new(Infos::new());
    for _ in 0..=steps.0.len() {
        let (within, _) = scope.bind(name, Bound::Steps(found.clone()));
        let next: Infos = steps
            .0
            .iter()
            .map(|(name, node)| (name.clone(), info(node, &within)))
            .collect();
        if next == *found {
            break;
        }

        found = Rc::new(next);
    }

    found
}

fn info(node: &Node, scope: &Scope) -> Info {
    let kind = Kind::of(node);
    let out = match node {
        Node::Step(step) => outputs_of(&step.out, &step.secret_out),
        Node::Resource(resource) => outputs_of(&resource.out, &resource.secret_out),
        // The real check of the `together` reports what is wrong with it.
        Node::Together(written) => together(&mut Cx::default(), "", written, scope),
        Node::Changed(_) => made::<ChangedOutputs>(),
        Node::Coverage(_) => made::<CoverageOutputs>(),
        Node::Approval(_) => made::<ApprovalOutputs>(),
        Node::Each(_) => made::<EachOutputs>(),
        Node::Follow(follow) => info(&follow.resource.0, scope).out,
    };

    Info { kind, out }
}

/// The union a follower is handed for a step: an arm for each state, with
/// what the step has in that state. Only a step that succeeded has
/// outputs, and one that expired has the ones it last had.
fn state(followed: &Info) -> Ty {
    let outputs = || {
        followed
            .out
            .iter()
            .filter(|(_, ty)| !matches!(ty, Ty::Secret(_)))
            .map(|(name, ty)| (name.clone(), ty.clone()))
    };
    let log = || [("log".to_owned(), Ty::String)];

    // The names are the ones the schema has for the states, which the nix
    // library makes the arms of.
    let Ty::Enum(names) = Ty::of::<State>() else {
        return Ty::Any;
    };

    Ty::Union(
        names
            .into_iter()
            .filter_map(|name| {
                let state: State = serde_json::from_value(Value::from(name.as_str())).ok()?;
                let has = match state {
                    State::Running | State::Failed => Ty::record(log()),
                    State::Success => Ty::record(outputs().chain(log())),
                    State::Expired => Ty::record(outputs()),
                    State::Pending | State::Skipped | State::Blocked => Ty::record([]),
                };

                Some((name, has))
            })
            .collect(),
    )
}

/// The place a step is written in, which says the kinds it can be.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Job,
    Each,
}

fn steps(cx: &mut Cx, at: &str, steps: &Steps, scope: &Scope, binder: &str, place: Place) {
    let mut needs: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (name, rules) in &steps.0 {
        let from = cx.reads.len();
        node(cx, &child(at, name), rules, scope, place);

        let read = cx.reads[from..]
            .iter()
            .filter(|read| read.binder == binder)
            .map(|read| read.step.clone())
            .collect();
        needs.insert(name, read);
    }

    // A step runs once every step it reads has, so one that reads itself
    // through others never does.
    for name in steps.0.keys() {
        let mut seen = BTreeSet::new();
        let mut next: Vec<&str> = needs[name.as_str()].iter().map(String::as_str).collect();
        while let Some(read) = next.pop() {
            if read == name {
                cx.wrong(&child(at, name), "waits for itself, so it never runs");

                break;
            }

            if seen.insert(read) {
                next.extend(needs.get(read).into_iter().flatten().map(String::as_str));
            }
        }
    }
}

/// A value for each of `systems`, which `whose` runs on, and the type of
/// each.
fn per_system(
    cx: &mut Cx,
    at: &str,
    values: &BTreeMap<String, Expr>,
    scope: &Scope,
    what: &str,
    (systems, whose): (&[String], &str),
) -> Vec<Ty> {
    for system in systems {
        if !values.contains_key(system) {
            cx.wrong(
                at,
                format!("has no {what} for `{system}`, which {whose} runs on"),
            );
        }
    }

    values
        .iter()
        .map(|(system, written)| {
            let at = child(at, system);
            if !systems.contains(system) {
                cx.wrong(&at, format!("is not a system {whose} runs on"));
            }

            infer(cx, &at, written, scope)
        })
        .collect()
}

/// Checks a field of a step that is left out or of one type.
fn field(cx: &mut Cx, at: &str, name: &str, written: &Option<Expr>, scope: &Scope, want: &Ty) {
    if let Some(written) = written {
        value(cx, &child(at, name), written, scope, want);
    }
}

/// The outputs a step or a command declares, with a secret one as a
/// `Ty::Secret`.
fn outputs_of(
    out: &BTreeMap<String, Type>,
    secret_out: &BTreeMap<String, Type>,
) -> BTreeMap<String, Ty> {
    declared(out)
        .chain(declared(secret_out).map(|(name, ty)| (name, Ty::secret(ty))))
        .collect()
}

/// The systems a step names, or those of the plan, and which of the two
/// they are.
fn systems_of(
    cx: &mut Cx,
    at: &str,
    written: &Option<Vec<String>>,
    scope: &Scope,
) -> (Vec<String>, &'static str) {
    let Some(systems) = written else {
        return (scope.world.systems.to_vec(), "the plan");
    };

    for (i, system) in systems.iter().enumerate() {
        if !scope.world.systems.contains(system) {
            cx.wrong(
                &child(&child(at, "systems"), &i.to_string()),
                "is not a system the plan runs on",
            );
        }
    }

    (systems.clone(), "the step")
}

/// The fields every program has, whichever kind it is written in.
struct Program<'a> {
    run: &'a PerSystem<Expr>,
    args: &'a Option<Expr>,
    env: &'a Option<Expr>,
    network: &'a Option<Expr>,
}

fn program(cx: &mut Cx, at: &str, program: Program, scope: &Scope, systems: &(Vec<String>, &str)) {
    let at_run = child(at, "run");
    for (system, ty) in program.run.0.keys().zip(per_system(
        cx,
        &at_run,
        &program.run.0,
        scope,
        "program",
        (&systems.0, systems.1),
    )) {
        if !Ty::Path.takes(&ty, false) {
            cx.wrong(
                &child(&at_run, system),
                format!("takes path, and is given {}", ty.label()),
            );
        }
    }

    // A secret reaches a program through its arguments and its
    // environment, and nothing else of a step takes one.
    let secret = scope.with_secrets(true);
    field(cx, at, "args", program.args, &secret, &Ty::list(Ty::Plain));
    field(
        cx,
        at,
        "env",
        program.env,
        &secret,
        &Ty::attrs(Ty::optional(Ty::String)),
    );
    field(cx, at, "network", program.network, scope, &Ty::Bool);
}

/// Checks the names of the outputs a step declares. `reserved` is true
/// where a reference reads what every step has before the outputs.
fn outputs(
    cx: &mut Cx,
    at: &str,
    out: &BTreeMap<String, Type>,
    secret_out: &BTreeMap<String, Type>,
    reserved: bool,
) {
    let reads = made::<Reads>();
    for (field, names) in [("out", out), ("secretOut", secret_out)] {
        for name in names.keys() {
            let at = child(&child(at, field), name);
            if reserved && reads.contains_key(name) {
                cx.wrong(
                    &at,
                    "is what every step has, so no output can be called this",
                );
            }

            if field == "secretOut" && out.contains_key(name) {
                cx.wrong(&at, "is an output too");
            }
        }
    }
}

fn step(cx: &mut Cx, at: &str, step: &Step, scope: &Scope) {
    let systems = systems_of(cx, at, &step.systems, scope);
    program(
        cx,
        at,
        Program {
            run: &step.run,
            args: &step.args,
            env: &step.env,
            network: &step.network,
        },
        scope,
        &systems,
    );
    outputs(cx, at, &step.out, &step.secret_out, true);
}

/// A command of a `resource`, which runs while its `when` holds.
fn command(cx: &mut Cx, at: &str, command: &Command, scope: &Scope, systems: &(Vec<String>, &str)) {
    let from = cx.reads.len();
    program(
        cx,
        at,
        Program {
            run: &command.run,
            args: &command.args,
            env: &command.env,
            network: &command.network,
        },
        scope,
        systems,
    );
    when(cx, at, &command.when, scope, from);
}

/// Checks the commands of a `together` in order, and gives the type of
/// each of its outputs. A command that is skipped skips every command that
/// reads it, so an output read from one that can be skipped may be missing.
fn together(cx: &mut Cx, at: &str, together: &Together, scope: &Scope) -> BTreeMap<String, Ty> {
    let systems = systems_of(cx, at, &together.systems, scope);
    let commands = &together.commands.0;

    // Every command with an id is known, so that a read of one written
    // later is told apart from a name that does not exist.
    let all: Infos = commands
        .iter()
        .filter_map(|command| {
            let info = Info {
                kind: Kind::Command,
                out: outputs_of(&command.out, &command.secret_out),
            };

            Some((command.id.clone()?, info))
        })
        .collect();
    let (inner, binder) = scope.bind("self", Bound::Steps(Rc::new(all)));

    let at_commands = child(at, "commands");
    let mut before = BTreeSet::new();
    let mut skippable = BTreeSet::new();
    for (index, written) in commands.iter().enumerate() {
        let at = child(&at_commands, &index.to_string());
        let from = cx.reads.len();
        program(
            cx,
            &at,
            Program {
                run: &written.run,
                args: &written.args,
                env: &written.env,
                network: &written.network,
            },
            &inner,
            &systems,
        );
        when(cx, &at, &written.when, &inner, from);

        let read: BTreeSet<String> = cx.reads[from..]
            .iter()
            .filter(|read| read.binder == binder)
            .map(|read| read.step.clone())
            .collect();
        let late: Vec<Read> = cx.reads[from..]
            .iter()
            .filter(|read| read.binder == binder && !before.contains(&read.step))
            .cloned()
            .collect();
        for read in late {
            let message = match &written.id {
                Some(id) if *id == read.step => "reads itself".to_owned(),
                _ => format!("reads `{}`, which runs after this command", read.step),
            };
            cx.wrong(&read.at, message);
        }

        match &written.id {
            Some(id) => {
                if written.when.is_some() || read.iter().any(|step| skippable.contains(step)) {
                    skippable.insert(id.clone());
                }

                if !before.insert(id.clone()) {
                    cx.wrong(
                        &child(&at, "id"),
                        "is the id of a command before this one too",
                    );
                }
            }
            None => {
                for (field, names) in [("out", &written.out), ("secretOut", &written.secret_out)] {
                    if !names.is_empty() {
                        cx.wrong(
                            &child(&at, field),
                            "is on a command with no `id`, so nothing can read it",
                        );
                    }
                }
            }
        }

        outputs(cx, &at, &written.out, &written.secret_out, false);
    }

    let at_out = child(at, "out");
    together
        .out
        .0
        .iter()
        .map(|(name, read)| {
            let from = cx.reads.len();
            let ty = infer(cx, &child(&at_out, name), read, &inner);
            let maybe = cx.reads[from..]
                .iter()
                .any(|read| read.binder == binder && skippable.contains(&read.step));
            let ty = if maybe { Ty::optional(ty) } else { ty };

            (name.clone(), ty)
        })
        .collect()
}

fn node(cx: &mut Cx, at: &str, node: &Node, scope: &Scope, place: Place) {
    let kind = Kind::of(node);
    let fits = match place {
        Place::Job => true,
        Place::Each => matches!(
            kind,
            Kind::Step | Kind::Resource | Kind::Together | Kind::Each
        ),
    };

    if !fits {
        cx.wrong(
            at,
            format!("is {}, which an `each` cannot make", kind.label()),
        );
    }

    let from = cx.reads.len();
    let condition = match node {
        Node::Step(written) => {
            step(cx, at, written, scope);

            &written.when
        }
        Node::Resource(resource) => {
            let systems = systems_of(cx, at, &resource.systems, scope);
            outputs(cx, at, &resource.out, &resource.secret_out, true);
            command(cx, &child(at, "create"), &resource.create, scope, &systems);

            let prev = Ty::record(outputs_of(&resource.out, &resource.secret_out));
            let (later, _) = scope.bind("prev", Bound::Value(prev));
            for (name, written) in [("update", &resource.update), ("destroy", &resource.destroy)] {
                if let Some(written) = written {
                    command(cx, &child(at, name), &written.0, &later, &systems);
                }
            }

            &resource.when
        }
        Node::Together(written) => {
            together(cx, at, written, scope);

            &written.when
        }
        Node::Changed(changed) => {
            value(cx, &child(at, "since"), &changed.since, scope, &Ty::String);
            value(cx, &child(at, "of"), &changed.of, scope, &Ty::Path);

            &changed.when
        }
        Node::Coverage(coverage) => {
            value(
                cx,
                &child(at, "against"),
                &coverage.against,
                scope,
                &Ty::String,
            );

            &coverage.when
        }
        Node::Approval(approval) => {
            field(cx, at, "message", &approval.message, scope, &Ty::String);

            &approval.when
        }
        Node::Each(each) => {
            let at_over = child(at, "over");
            let item = match infer(cx, &at_over, &each.over, scope) {
                Ty::List(of) => *of,
                Ty::Any => Ty::Any,
                other => {
                    cx.wrong(
                        &at_over,
                        format!("takes a list, and is given {}", other.label()),
                    );

                    Ty::Any
                }
            };

            let (scope, _) = scope.bind("item", Bound::Value(item));
            let at = child(at, "body");
            let body = &each.body.0;
            value(cx, &child(&at, "key"), &body.key, &scope, &Ty::String);
            field(cx, &at, "after", &body.after, &scope, &Ty::list(Ty::String));
            self::node(cx, &child(&at, "do"), &body.r#do, &scope, Place::Each);

            &None
        }
        Node::Follow(follow) => {
            let at_of = child(at, "of");
            let followed = match &follow.of {
                Expr::Map(several) => Ty::record(several.iter().map(|(name, one)| {
                    (
                        name.clone(),
                        self::followed(cx, &child(&at_of, name), one, scope),
                    )
                })),
                one => self::followed(cx, &at_of, one, scope),
            };

            let (scope, _) = scope.bind("state", Bound::Value(followed));
            let at = child(at, "resource");
            match follow.resource.0.as_ref() {
                wrapped @ Node::Resource(_) => self::node(cx, &at, wrapped, &scope, Place::Job),
                other => cx.wrong(
                    &at,
                    format!(
                        "takes a `resource`, and is given {}",
                        Kind::of(other).label()
                    ),
                ),
            }

            &None
        }
    };

    when(cx, at, condition, scope, from);
}

/// The state union of the step a follower names.
fn followed(cx: &mut Cx, at: &str, of: &Expr, scope: &Scope) -> Ty {
    let known = match of {
        Expr::Special(Special::Ref(path)) => scope
            .step(path)
            .filter(|(.., rest)| rest.is_empty())
            .map(|(_, _, info, _)| state(info)),
        _ => None,
    };

    match (infer(cx, at, of, scope), known) {
        (Ty::Node(_), Some(state)) => state,
        (Ty::Any, _) => Ty::Any,
        (other, _) => {
            cx.wrong(at, format!("takes a step, and is given {}", other.label()));

            Ty::Any
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Says {
    Failed,
    Blocked,
    Settled,
    /// The step is named, and may have ended any way.
    Unsure,
}

/// The steps a condition tests the state of. `sure` is false under an
/// `any` or a `not`, where the condition can hold without this part.
fn says(of: &Expr, scope: &Scope, sure: bool, found: &mut BTreeMap<(String, String), Says>) {
    let special = match of {
        Expr::List(all) => {
            for one in all {
                says(one, scope, sure, found);
            }

            return;
        }
        Expr::Special(special) => special,
        _ => return,
    };

    match special {
        Special::Ref(path) => {
            let Some((binder, step, _, [state])) = scope.step(path) else {
                return;
            };

            let said = match (state.as_str(), sure) {
                ("failed" | "blocked" | "settled", false) => Says::Unsure,
                ("failed", true) => Says::Failed,
                ("blocked", true) => Says::Blocked,
                ("settled", true) => Says::Settled,
                _ => return,
            };

            found
                .entry((binder.to_owned(), step))
                .and_modify(|known| {
                    if *known != said {
                        *known = Says::Unsure;
                    }
                })
                .or_insert(said);
        }
        Special::All(all) => {
            for one in all {
                says(one, scope, sure, found);
            }
        }
        Special::Any(some) => {
            for one in some {
                says(one, scope, false, found);
            }
        }
        Special::Not(one) => says(one, scope, false, found),
        _ => {}
    }
}

/// A read waits for the step it names to succeed unless `when` says
/// otherwise, and then some of what it would read is not there. `from` is
/// where the reads of the step start.
fn when(cx: &mut Cx, at: &str, condition: &Option<Expr>, scope: &Scope, from: usize) {
    let Some(condition) = condition else {
        return;
    };

    let reads = cx.reads[from..].to_vec();
    cond(cx, &child(at, "when"), condition, scope);

    let mut said = BTreeMap::new();
    says(condition, scope, true, &mut said);
    for read in reads {
        let Some(says) = said.get(&(read.binder, read.step.clone())) else {
            continue;
        };

        let step = read.step;
        let message = match (read.what, says) {
            (What::State, _) | (What::Log, Says::Failed | Says::Settled) => continue,
            (What::Out, Says::Failed) => {
                format!(
                    "reads an output of `{step}`, which `when` says has failed, and a failed step has none"
                )
            }
            (What::Out, Says::Settled) => format!(
                "reads an output of `{step}`, which may not exist: `when` only says the step has ended"
            ),
            (What::Out | What::Log, Says::Blocked) => {
                format!("reads `{step}`, which `when` says could not run, so it has nothing")
            }
            (What::Out, Says::Unsure) => format!(
                "reads an output of `{step}`, and `when` does not say that the step succeeded"
            ),
            (What::Log, Says::Unsure) => {
                format!("reads the log of `{step}`, and `when` does not say that the step ran")
            }
        };
        cx.wrong(&read.at, message);
    }
}

/// Checks a value against the type its place takes.
fn value(cx: &mut Cx, at: &str, expr: &Expr, scope: &Scope, want: &Ty) {
    let mismatch = |cx: &mut Cx, given: &str| {
        cx.wrong(at, format!("takes {}, and is given {given}", want.label()));
    };

    match (expr, want.inner()) {
        (Expr::Special(_), _) | (_, Ty::Any) => {
            let have = infer(cx, at, expr, scope);
            if !want.takes(&have, scope.secrets) {
                mismatch(cx, &have.label());
            }
        }
        (Expr::Null, _) if matches!(want, Ty::Optional(_) | Ty::Plain) => {}
        (Expr::Null, _) => mismatch(cx, "nothing"),
        (Expr::Bool(_), Ty::Bool | Ty::Plain) => {}
        (Expr::Int(_), Ty::Int | Ty::Number | Ty::Plain) => {}
        (Expr::Number(_), Ty::Number | Ty::Plain) => {}
        (Expr::String(_), Ty::String | Ty::Path | Ty::Plain) => {}
        (Expr::String(text), Ty::Enum(values)) => {
            if !values.contains(text) {
                mismatch(cx, &format!("`{text}`"));
            }
        }
        (Expr::List(items), Ty::List(of)) => {
            for (index, item) in items.iter().enumerate() {
                value(cx, &child(at, &index.to_string()), item, scope, of);
            }
        }
        (Expr::Map(fields), Ty::Record(_)) => record(cx, at, fields, scope, want.inner()),
        (Expr::Map(fields), Ty::Attrs(of)) => {
            for (name, field) in fields {
                value(cx, &child(at, name), field, scope, of);
            }
        }
        (Expr::Bool(_), _) => mismatch(cx, "bool"),
        (Expr::Int(_), _) => mismatch(cx, "int"),
        (Expr::Number(_), _) => mismatch(cx, "number"),
        (Expr::String(_), _) => mismatch(cx, "string"),
        (Expr::List(_), _) => mismatch(cx, "a list"),
        (Expr::Map(_), _) => mismatch(cx, "a set"),
    }
}

fn record(cx: &mut Cx, at: &str, given: &BTreeMap<String, Expr>, scope: &Scope, want: &Ty) {
    let Ty::Record(fields) = want else {
        return;
    };

    for (name, written) in given {
        match fields.get(name) {
            Some(field) => value(cx, &child(at, name), written, scope, &field.ty),
            None => cx.wrong(&child(at, name), "is not known here"),
        }
    }

    for (name, field) in fields {
        if field.required && !given.contains_key(name) {
            cx.wrong(&child(at, name), "is missing");
        }
    }
}

/// Checks something that holds or does not: a bool, or a list of them,
/// which holds if all of them do. A secret is never one.
fn cond(cx: &mut Cx, at: &str, expr: &Expr, scope: &Scope) {
    if let Expr::List(all) = expr {
        for (index, one) in all.iter().enumerate() {
            cond(cx, &child(at, &index.to_string()), one, scope);
        }

        return;
    }

    let have = infer(cx, at, expr, &scope.with_secrets(false));
    if !matches!(have, Ty::Bool | Ty::Any) {
        cx.wrong(
            at,
            format!("takes a condition, and is given {}", have.label()),
        );
    }
}

/// The one type several values are of, or any value if they differ.
fn common(types: impl Iterator<Item = Ty>) -> Ty {
    let types: Vec<Ty> = types.collect();
    let secret = types.iter().any(Ty::holds_secret);
    let mut types = types.into_iter();
    let Some(first) = types.next() else {
        return Ty::Any;
    };

    let merged = types.fold(first, |known, next| {
        if known.takes(&next, true) {
            known
        } else if next.takes(&known, true) {
            next
        } else if known.is_text() && next.is_text() {
            Ty::String
        } else {
            Ty::Plain
        }
    });

    // Nothing says which of the values is read, so a secret among them
    // makes what is read one.
    if secret && !merged.holds_secret() {
        Ty::secret(merged)
    } else {
        merged
    }
}

/// The type of a value, with everything it refers to checked.
fn infer(cx: &mut Cx, at: &str, expr: &Expr, scope: &Scope) -> Ty {
    let special = match expr {
        Expr::Special(special) => special,
        Expr::Null => return Ty::Optional(Box::new(Ty::Any)),
        Expr::Bool(_) => return Ty::Bool,
        Expr::Int(_) => return Ty::Int,
        Expr::Number(_) => return Ty::Number,
        Expr::String(_) => return Ty::String,
        Expr::List(items) => {
            let types: Vec<Ty> = items
                .iter()
                .enumerate()
                .map(|(index, item)| infer(cx, &child(at, &index.to_string()), item, scope))
                .collect();

            return Ty::list(common(types.into_iter()));
        }
        Expr::Map(fields) => {
            let fields: Vec<(String, Ty)> = fields
                .iter()
                .map(|(name, field)| (name.clone(), infer(cx, &child(at, name), field, scope)))
                .collect();

            return Ty::record(fields);
        }
    };

    // A secret anywhere in a value makes what is made of it one.
    let kept = |of: &Ty, made: Ty| {
        if of.holds_secret() {
            Ty::secret(made)
        } else {
            made
        }
    };

    match special {
        Special::Ref(path) => match resolve(cx, at, path, scope) {
            Ok(ty) => ty,
            Err(message) => {
                cx.wrong(at, message);

                Ty::Any
            }
        },
        Special::Concat(parts) => {
            let mut secret = false;
            for (index, part) in parts.iter().enumerate() {
                let at = child(at, &index.to_string());
                let have = infer(cx, &at, part, scope);
                let text = match &have {
                    Ty::Secret(of) if scope.secrets => {
                        secret = true;

                        of.as_ref()
                    }
                    have => have,
                };

                if !text.is_text() {
                    cx.wrong(
                        &at,
                        format!("is {}, which cannot be put in text", have.label()),
                    );
                }
            }

            if secret {
                Ty::secret(Ty::String)
            } else {
                Ty::String
            }
        }
        Special::Text { text, .. } => {
            value(cx, at, text, scope, &Ty::String);

            Ty::String
        }
        Special::Build { .. } => Ty::Path,
        Special::Function(_) => {
            cx.wrong(
                at,
                "is a function, and nothing is handed to a function here",
            );

            Ty::Any
        }
        Special::Data(build) => {
            value(cx, at, build, scope, &Ty::Path);

            Ty::Path
        }
        Special::Secret {
            name,
            scope: asked,
            part,
        } => secret(cx, at, name, !asked.is_empty(), *part, scope),
        Special::Eq(left, right) => {
            let left = infer(cx, at, left, scope);
            let right = infer(cx, at, right, scope);
            if !left.inner().takes(right.inner(), false)
                && !right.inner().takes(left.inner(), false)
            {
                cx.wrong(
                    at,
                    format!("compares {} with {}", left.label(), right.label()),
                );
            }

            Ty::Bool
        }
        Special::Gt(left, right)
        | Special::Gte(left, right)
        | Special::Lt(left, right)
        | Special::Lte(left, right) => {
            value(cx, at, left, scope, &Ty::Number);
            value(cx, at, right, scope, &Ty::Number);

            Ty::Bool
        }
        Special::Matches(text, written) => {
            value(cx, at, text, scope, &Ty::String);
            if let Err(error) = pattern(written) {
                cx.wrong(
                    at,
                    format!(
                        "matches against `{written}`, which is not a regular expression: {error}"
                    ),
                );
            }

            Ty::Bool
        }
        Special::Is(of, arm) => {
            let have = infer(cx, at, of, scope);
            match have.arms() {
                Some(arms) if arms.contains_key(arm) => {}
                _ if have == Ty::Any => {}
                _ => cx.wrong(
                    at,
                    format!("asks if {} is `{arm}`, which it never is", have.label()),
                ),
            }

            Ty::Bool
        }
        Special::Not(of) => {
            cond(cx, at, of, scope);

            Ty::Bool
        }
        Special::Any(of) | Special::All(of) => {
            for (index, one) in of.iter().enumerate() {
                cond(cx, &child(at, &index.to_string()), one, scope);
            }

            Ty::Bool
        }
        Special::Pick(held, yes, no) => {
            cond(cx, at, held, scope);
            let yes = infer(cx, at, yes, scope);
            let no = infer(cx, at, no, scope);

            common([yes, no].into_iter())
        }
        Special::Contains(list, item) => {
            let element = list_of(cx, at, list, scope);
            let item = infer(cx, at, item, scope);
            if !element.takes(&item, false) && !item.takes(&element, false) {
                cx.wrong(
                    at,
                    format!(
                        "looks for {} in a list of {}",
                        item.label(),
                        element.label()
                    ),
                );
            }

            Ty::Bool
        }
        Special::Length(of) => {
            match infer(cx, at, of, scope) {
                Ty::List(_) | Ty::String | Ty::Any => {}
                other => cx.wrong(
                    at,
                    format!("takes the length of {}, which has none", other.label()),
                ),
            }

            Ty::Int
        }
        Special::At(list, index) => {
            value(cx, at, index, scope, &Ty::Int);

            list_of(cx, at, list, scope)
        }
        Special::ParseNumber(text) => {
            value(cx, at, text, scope, &Ty::String);

            Ty::Number
        }
        Special::ParseBool(text) => {
            value(cx, at, text, scope, &Ty::String);

            Ty::Bool
        }
        Special::ToJson(of) => {
            let of = infer(cx, at, of, scope);

            kept(&of, Ty::String)
        }
        Special::FromJson { r#type, text } => {
            value(cx, at, text, scope, &Ty::String);

            Ty::declared(r#type)
        }
        Special::Match { of, r#as, arms } => {
            let have = infer(cx, &child(at, "of"), of, scope);
            let known = match have.arms() {
                Some(known) => known,
                None if have == Ty::Any => BTreeMap::new(),
                None => {
                    cx.wrong(
                        at,
                        format!("matches on {}, which has no arms", have.label()),
                    );

                    return Ty::Any;
                }
            };

            let mut types = Vec::new();
            for (arm, gives) in arms {
                let at = child(&child(at, "arms"), arm);
                if have != Ty::Any && !known.contains_key(arm) {
                    cx.wrong(&at, format!("is no arm of {}", have.label()));
                }

                let held = known.get(arm).cloned().unwrap_or(Ty::Any);
                types.push(infer(cx, &at, gives, &scope.naming(r#as, held)));
            }

            let gives = common(types.into_iter());
            if known.keys().all(|arm| arms.contains_key(arm)) {
                gives
            } else {
                // An arm that is left out gives nothing.
                Ty::optional(gives)
            }
        }
        Special::Map { of, r#as, to } => {
            let item = list_of(cx, &child(at, "of"), of, scope);
            let to = infer(cx, &child(at, "to"), to, &scope.naming(r#as, item));

            Ty::list(to)
        }
        Special::Filter { of, r#as, to } => {
            let item = list_of(cx, &child(at, "of"), of, scope);
            cond(cx, &child(at, "to"), to, &scope.naming(r#as, item.clone()));

            Ty::list(item)
        }
    }
}

/// The type of the elements of a value that has to be a list.
fn list_of(cx: &mut Cx, at: &str, list: &Expr, scope: &Scope) -> Ty {
    match infer(cx, at, list, scope) {
        Ty::List(of) => *of,
        Ty::Any => Ty::Any,
        other => {
            cx.wrong(at, format!("takes a list, and is given {}", other.label()));

            Ty::Any
        }
    }
}

/// The type of a secret a step names, by what the project declares it as.
fn secret(
    cx: &mut Cx,
    at: &str,
    name: &str,
    scoped: bool,
    part: Option<SecretPart>,
    scope: &Scope,
) -> Ty {
    let Some(declared) = scope.world.secrets.get(name) else {
        cx.wrong(at, format!("is `{name}`, and no project declares it"));

        return Ty::secret(Ty::Any);
    };

    match declared {
        Secret::GithubApp { .. } if !scoped => cx.wrong(
            at,
            format!("is the app `{name}`, which is asked for a token of one scope"),
        ),
        Secret::Raw { .. } | Secret::AwsRole { .. } if scoped => cx.wrong(
            at,
            format!("is `{name}`, which is not an app and has no scope to ask for"),
        ),
        _ => {}
    }

    match (declared, part) {
        (Secret::AwsRole { .. }, Some(SecretPart::Env)) => Ty::secret(Ty::attrs(Ty::String)),
        (Secret::AwsRole { .. }, None) => {
            cx.wrong(
                at,
                format!("is the role `{name}`, and a step is given its `env`"),
            );

            Ty::secret(Ty::Any)
        }
        (_, Some(SecretPart::Env)) => {
            cx.wrong(
                at,
                format!("is `{name}`, which is not a role and has no `env`"),
            );

            Ty::secret(Ty::Any)
        }
        (_, None) => Ty::secret(Ty::String),
    }
}

fn resolve(cx: &mut Cx, at: &str, path: &[String], scope: &Scope) -> Result<Ty, String> {
    let Some((root, rest)) = path.split_first() else {
        return Err("refers to nothing".to_owned());
    };

    match scope.names.get(root) {
        None => return Err(format!("reads `{root}`, which is not known here")),
        Some(Bound::Value(ty)) => return along(ty, rest, &shown(root)),
        Some(Bound::Steps(_)) => {}
    }

    let Some(first) = rest.first() else {
        return Err("reads every step, and has to name one".to_owned());
    };

    let Some((binder, name, info, rest)) = scope.step(path) else {
        return Err(format!("reads the step `{first}`, and there is none"));
    };

    let (what, ty) = match rest {
        [] if info.kind == Kind::Command => {
            return Err(format!(
                "reads the command `{name}` whole, and has to name one of its outputs"
            ));
        }
        [] => (What::State, Ok(Ty::Node(info.kind))),
        [read, further @ ..] => {
            // A command has its outputs and nothing else.
            let builtin = made::<Reads>()
                .remove(read)
                .filter(|_| further.is_empty() && info.kind != Kind::Command);
            match (builtin, read.as_str(), info.out.get(read)) {
                (Some(ty), "log", _) => (What::Log, Ok(ty)),
                (Some(ty), _, _) => (What::State, Ok(ty)),
                (None, _, Some(out)) => {
                    // The results of an `each` are there once every element
                    // has ended, however it did.
                    let what = match info.kind {
                        Kind::Each => What::State,
                        _ => What::Out,
                    };

                    (what, along(out, further, &format!("`{name}`")))
                }
                (None, _, None) => (
                    What::Out,
                    Err(format!(
                        "reads `{}`, which the step `{name}` does not have",
                        rest.join(".")
                    )),
                ),
            }
        }
    };

    cx.reads.push(Read {
        binder: binder.to_owned(),
        step: name,
        what,
        at: at.to_owned(),
    });

    ty
}

/// A name a value is read under, as an author knows it. The plan names what
/// a `match` or a `map` hands over itself, and no author wrote that name.
fn shown(root: &str) -> String {
    match root.split_once('/') {
        Some(("arm", _)) => "the arm".to_owned(),
        Some(("element", _)) => "the element".to_owned(),
        Some((name, _)) => format!("`{name}`"),
        None => format!("`{root}`"),
    }
}

/// `root` is what an error calls the value. What an arm of a union holds
/// is read inside a `match`, under the name that gives it.
fn along(ty: &Ty, rest: &[String], root: &str) -> Result<Ty, String> {
    let mut ty = ty.clone();
    // What is read from a value that may not be there may not be there.
    let mut maybe = false;

    for name in rest {
        let missing = || format!("reads `{}`, which {root} does not have", rest.join("."));
        ty = match ty {
            Ty::Any => Ty::Any,
            Ty::Record(mut fields) => fields.remove(name).ok_or_else(missing)?.ty,
            Ty::Attrs(of) => *of,
            Ty::Optional(of) => {
                maybe = true;

                along(&of, std::slice::from_ref(name), root)?
            }
            other => match other.arms() {
                Some(arms) if arms.contains_key(name) => {
                    return Err(format!(
                        "reads the arm `{name}` of {root}, which only a `match` hands over"
                    ));
                }
                _ => return Err(missing()),
            },
        };
    }

    Ok(if maybe { Ty::optional(ty) } else { ty })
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
