mod graph;
mod kinds;
mod schema;
mod secrets;
mod triggers;
mod values;

use std::collections::BTreeSet;

use serde_json::{Value, json};

fn reference(path: &[&str]) -> Value {
    json!({ "$ref": path })
}

/// `base` with the fields of `with` laid over it.
fn over(mut base: Value, with: Value) -> Value {
    base.as_object_mut()
        .unwrap()
        .extend(with.as_object().unwrap().clone());

    base
}

fn step(with: Value) -> Value {
    over(
        json!({ "kind": "step", "run": { "x86_64-linux": "sh" } }),
        with,
    )
}

/// A plan with one project, `/`.
fn plan(project: Value) -> Value {
    json!({
        "version": 3,
        "systems": ["x86_64-linux"],
        "projects": { "/": project },
    })
}

/// A project with a job `j` that a pull request starts, and a secret of
/// each kind.
fn job(steps: Value) -> Value {
    json!({
        "secrets": {
            "key": { "kind": "raw", "key": "k" },
            "app": { "kind": "githubApp", "vault": { "kind": "repo" }, "key": "a" },
            "role": { "kind": "awsRole", "vault": { "kind": "custom", "name": "prod" }, "key": "r" },
        },
        "jobs": {
            "j": { "on": { "pullRequest": {} }, "steps": steps },
        },
    })
}

/// The same job with `with` laid over it.
fn job_with(steps: Value, with: Value) -> Value {
    let mut project = job(steps);
    project["jobs"]["j"] = over(project["jobs"]["j"].take(), with);

    project
}

fn secret(name: &str) -> Value {
    json!({ "$secret": { "name": name } })
}

/// A step that returns `id` and `url`, and the secret `token`.
fn made() -> Value {
    step(json!({
        "out": { "id": { "type": "int" }, "url": { "type": "string" } },
        "secretOut": { "token": { "type": "string" } },
    }))
}

fn problems(plan: &Value) -> Vec<String> {
    match brawl_rules::read(plan) {
        Ok(_) => Vec::new(),
        Err(problems) => problems
            .into_iter()
            .map(|problem| match problem.help {
                Some(help) => format!("{} {} ({help})", problem.pointer, problem.message),
                None => format!("{} {}", problem.pointer, problem.message),
            })
            .collect(),
    }
}

#[track_caller]
fn refused(plan: Value, part: &str, message: &str) {
    let found = problems(&plan);

    assert!(
        found
            .iter()
            .any(|problem| problem.contains(part) && problem.contains(message)),
        "expected `{part}` to be refused with `{message}`, and found {found:#?}"
    );
}

#[track_caller]
fn accepted(plan: Value) {
    assert_eq!(problems(&plan), Vec::<String>::new());
}

/// A command that runs `sh`, with the fields of `with`.
fn command(with: Value) -> Value {
    over(json!({ "run": { "x86_64-linux": "sh" } }), with)
}

fn graph(plan: &Value) -> brawl_rules::graph::Graph {
    brawl_rules::plan(plan).unwrap_or_else(|problems| panic!("{problems:#?}"))
}

/// A project with a step `plan` that writes a secret output from `app`, a step `apply` that
/// reads it and is handed `role`, and a resource whose `destroy` reads its own secret output.
fn secret_flow(run: &str, site: &str) -> Value {
    plan(job(json!({
        "plan": step(json!({
            "run": { "x86_64-linux": format!("/nix/store/{run}-plan/bin/plan") },
            "args": [{ "$data": format!("/nix/store/{site}-site") }],
            "env": { "T": { "$secret": { "name": "app", "scope": { "contents": "read" } } } },
            "secretOut": { "file": { "type": "string" } },
        })),
        "apply": step(json!({
            "args": [reference(&["steps", "plan", "file"])],
            "env": { "$secret": { "name": "role", "part": "env" } },
        })),
        "comment": {
            "kind": "resource",
            "secretOut": { "token": { "type": "string" } },
            "create": command(json!({})),
            "destroy": command(json!({ "env": { "T": reference(&["prev", "token"]) } })),
        },
    })))
}

const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
