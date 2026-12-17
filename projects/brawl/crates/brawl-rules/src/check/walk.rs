//! The walk over projects, jobs and steps, which gives each value the type its place takes.

use super::*;

pub(super) fn project(cx: &mut Cx, at: &str, project: &Project, world: &World) {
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
pub(super) fn patterns(cx: &mut Cx, at: &str, written: &[String]) {
    for (index, one) in written.iter().enumerate() {
        if let Err(error) = pattern(one) {
            cx.wrong(
                &child(at, &index.to_string()),
                format!("is not a regular expression: {error}"),
            );
        }
    }
}

pub(super) fn job(cx: &mut Cx, at: &str, job: &Job, world: &World) {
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

    // A job without exactly one trigger has no event to check the steps against, and its
    // trigger is the one problem reported.
    let event = match <[Ty; 1]>::try_from(events) {
        Ok([event]) => event,
        Err(_) => Ty::Any,
    };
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

pub(super) fn dispatch_field(cx: &mut Cx, at: &str, field: &DispatchField, world: &World) {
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

pub(super) fn declared(types: &BTreeMap<String, Type>) -> impl Iterator<Item = (String, Ty)> + '_ {
    types
        .iter()
        .map(|(name, ty)| (name.clone(), Ty::declared(ty)))
}

/// The fields of a value brawl makes itself.
pub(super) fn made<T: JsonSchema>() -> BTreeMap<String, Ty> {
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
pub(super) fn infos(steps: &Steps, scope: &Scope, name: &str) -> Rc<Infos> {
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

pub(super) fn info(node: &Node, scope: &Scope) -> Info {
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
pub(super) fn state(followed: &Info) -> Ty {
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
pub(super) enum Place {
    Job,
    Each,
}

pub(super) fn steps(
    cx: &mut Cx,
    at: &str,
    steps: &Steps,
    scope: &Scope,
    binder: &str,
    place: Place,
) {
    let mut needs: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (name, rules) in &steps.0 {
        let from = cx.reads.len();
        node(cx, &child(at, name), rules, scope, place);

        let read = cx.reads[from..]
            .iter()
            .filter(|read| read.binder == binder)
            .map(|read| read.step.clone())
            .collect::<BTreeSet<_>>();
        cx.needs.insert(child(at, name), read.clone());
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
pub(super) fn per_system(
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
pub(super) fn field(
    cx: &mut Cx,
    at: &str,
    name: &str,
    written: &Option<Expr>,
    scope: &Scope,
    want: &Ty,
) {
    if let Some(written) = written {
        value(cx, &child(at, name), written, scope, want);
    }
}

/// The outputs a step or a command declares, with a secret one as a
/// `Ty::Secret`.
pub(super) fn outputs_of(
    out: &BTreeMap<String, Type>,
    secret_out: &BTreeMap<String, Type>,
) -> BTreeMap<String, Ty> {
    declared(out)
        .chain(declared(secret_out).map(|(name, ty)| (name, Ty::secret(ty))))
        .collect()
}

/// The systems a step names, or those of the plan, and which of the two
/// they are.
pub(super) fn systems_of(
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
pub(super) struct Program<'a> {
    run: &'a PerSystem<Expr>,
    args: &'a Option<Expr>,
    env: &'a Option<Expr>,
}

pub(super) fn program(
    cx: &mut Cx,
    at: &str,
    program: Program,
    scope: &Scope,
    systems: &(Vec<String>, &str),
) {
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
                format!("expected a path, got {}", ty.named()),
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
}

/// Checks the names of the outputs a step declares. `reserved` is true
/// where a reference reads what every step has before the outputs.
pub(super) fn outputs(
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

pub(super) fn step(cx: &mut Cx, at: &str, step: &Step, scope: &Scope) {
    let systems = systems_of(cx, at, &step.systems, scope);
    program(
        cx,
        at,
        Program {
            run: &step.run,
            args: &step.args,
            env: &step.env,
        },
        scope,
        &systems,
    );
    outputs(cx, at, &step.out, &step.secret_out, true);
}

/// A command of a `resource`, which runs while its `when` holds.
pub(super) fn command(
    cx: &mut Cx,
    at: &str,
    command: &Command,
    scope: &Scope,
    systems: &(Vec<String>, &str),
) {
    let from = cx.reads.len();
    program(
        cx,
        at,
        Program {
            run: &command.run,
            args: &command.args,
            env: &command.env,
        },
        scope,
        systems,
    );
    when(cx, at, &command.when, scope, from);
}

/// Checks the commands of a `together` in order, and gives the type of
/// each of its outputs. A command that is skipped skips every command that
/// reads it, so an output read from one that can be skipped may be missing.
pub(super) fn together(
    cx: &mut Cx,
    at: &str,
    together: &Together,
    scope: &Scope,
) -> BTreeMap<String, Ty> {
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

pub(super) fn node(cx: &mut Cx, at: &str, node: &Node, scope: &Scope, place: Place) {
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
                    cx.wrong(&at_over, format!("expected a list, got {}", other.named()));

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
                    format!("expected a `resource`, got {}", Kind::of(other).label()),
                ),
            }

            &None
        }
    };

    when(cx, at, condition, scope, from);
}

/// The state union of the step a follower names.
pub(super) fn followed(cx: &mut Cx, at: &str, of: &Expr, scope: &Scope) -> Ty {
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
            cx.wrong(at, format!("expected a step, got {}", other.named()));

            Ty::Any
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Says {
    Failed,
    Blocked,
    Settled,
    /// The step is named, and may have ended any way.
    Unsure,
}

/// The steps a condition tests the state of. `sure` is false under an
/// `any` or a `not`, where the condition can hold without this part.
pub(super) fn says(
    of: &Expr,
    scope: &Scope,
    sure: bool,
    found: &mut BTreeMap<(String, String), Says>,
) {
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
pub(super) fn when(cx: &mut Cx, at: &str, condition: &Option<Expr>, scope: &Scope, from: usize) {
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
