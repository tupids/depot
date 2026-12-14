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
            "key": { "kind": "raw", "vault": "k" },
            "app": { "kind": "githubApp", "vault": "a" },
            "role": { "kind": "awsRole", "vault": "r" },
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
    match crate::read(plan) {
        Ok(_) => Vec::new(),
        Err(problems) => problems
            .into_iter()
            .map(|problem| format!("{} {}", problem.pointer, problem.message))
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

#[test]
fn reads_a_plan() {
    let read = crate::read(&plan(job(
        json!({ "a": step(json!({ "args": ["a", 1, true] })) }),
    )))
    .unwrap();

    assert!(read.projects["/"].0.jobs["j"].steps.0.0.contains_key("a"));
}

#[test]
fn a_plan_fits_the_schema() {
    refused(
        plan(job(json!({ "a": step(json!({ "netwrok": true })) }))),
        "/steps/a",
        "unknown field `netwrok`",
    );

    refused(
        plan(job(json!({ "a": { "kind": "stepp" } }))),
        "/steps/a",
        "unknown variant `stepp`",
    );

    refused(
        plan(job(
            json!({ "a": step(json!({ "args": [{ "$reff": ["event"] }] })) }),
        )),
        "/steps/a",
        "unknown variant `$reff`",
    );

    let mut old = plan(job(json!({})));
    old["version"] = json!(1);
    refused(old, "/version", "this brawl reads version 3");
}

/// The nix library makes what the schema names without checking it.
#[test]
fn the_schema_names_what_exists() {
    fn parts<'s>(schema: &'s Value, found: &mut Vec<&'s Value>) {
        match schema {
            Value::Object(fields) => {
                found.push(schema);
                fields.values().for_each(|field| parts(field, found));
            }
            Value::Array(items) => items.iter().for_each(|item| parts(item, found)),
            _ => {}
        }
    }

    let schema = crate::schema().to_value();
    let mut all = Vec::new();
    parts(&schema, &mut all);

    let scopes: BTreeSet<&str> = all
        .iter()
        .filter_map(|part| part["x-scope"].as_str())
        .chain(["self"])
        .collect();

    for part in &all {
        // A special value has its fields under its one key.
        let own = &part["properties"];
        let inner = own
            .as_object()
            .and_then(|own| own.values().next())
            .map(|only| &only["properties"]);
        let has = |name: &str| {
            own.get(name).is_some() || inner.is_some_and(|inner| inner.get(name).is_some())
        };

        for param in part["x-params"].as_array().into_iter().flatten() {
            let name = param.as_str().unwrap();

            assert!(has(name), "`x-params` names `{name}` in {part}");
        }

        // What is made for each entry of the rules, or of a function, is
        // given fields of its own.
        let named = [
            (&part["x-each"], ["name", "rest", "choose"].as_slice()),
            (&part["x-arms"], ["of", "as", "arms"].as_slice()),
            (&part["x-items"], ["of", "as", "to"].as_slice()),
        ];
        for (keyword, fields) in named {
            for field in fields {
                if let Some(name) = keyword[*field].as_str() {
                    assert!(has(name), "`{name}` is no field of {part}");
                }
            }
        }

        for path in [&part["x-declared"]]
            .into_iter()
            .chain(part["x-each"]["in"].as_array().into_iter().flatten())
        {
            if let Some(scope) = path[0].as_str() {
                assert!(scopes.contains(scope), "`{scope}` is no `x-scope`");
            }
        }
    }
}

#[test]
fn references() {
    let reads = |path: &[&str]| {
        plan(job(json!({
            "made": made(),
            "group.inner": made(),
            "a": step(json!({ "args": [reference(path)] })),
        })))
    };

    accepted(reads(&["event", "number"]));
    accepted(reads(&["steps", "made", "id"]));
    accepted(reads(&["steps", "made", "log"]));
    // A step a function returned next to others is named after the group.
    accepted(reads(&["steps", "group", "inner", "url"]));

    refused(
        reads(&["inputs", "pr"]),
        "/steps/a/args/0",
        "reads `inputs`",
    );
    refused(
        reads(&["event", "nope"]),
        "/steps/a/args/0",
        "`event` does not have",
    );
    refused(
        reads(&["steps", "nope", "id"]),
        "/steps/a/args/0",
        "reads the step `nope`, and there is none",
    );
    refused(
        reads(&["steps", "made", "nope"]),
        "/steps/a/args/0",
        "the step `made` does not have",
    );
    refused(reads(&["steps"]), "/steps/a/args/0", "has to name one");
    refused(
        reads(&["steps", "made"]),
        "/steps/a/args/0",
        "is given a step",
    );

    // An output cannot have the name of what every step has.
    refused(
        plan(job(
            json!({ "a": step(json!({ "out": { "log": { "type": "string" } } })) }),
        )),
        "/steps/a/out/log",
        "is what every step has",
    );
}

#[test]
fn a_step_cannot_wait_for_itself() {
    let waits = plan(job(json!({
        "a": step(json!({ "args": [reference(&["steps", "b", "x"])], "out": { "x": { "type": "int" } } })),
        "b": step(json!({ "when": reference(&["steps", "a", "failed"]), "out": { "x": { "type": "int" } } })),
    })));

    refused(waits, "/steps/a", "waits for itself");
}

#[test]
fn values_are_of_the_type_their_place_takes() {
    let with = |fields: Value| plan(job(json!({ "made": made(), "a": step(fields) })));

    accepted(with(json!({
        "args": ["a", 1, 1.5, true, reference(&["steps", "made", "id"])],
        "env": { "A": "x", "B": reference(&["steps", "made", "url"]) },
        "network": true,
    })));

    refused(
        with(json!({ "network": "yes" })),
        "/steps/a/network",
        "takes bool",
    );
    refused(
        with(json!({ "args": "a" })),
        "/steps/a/args",
        "takes a list",
    );
    refused(
        with(json!({ "env": { "A": [1] } })),
        "/steps/a/env/A",
        "is given a list",
    );
    // An argument is one piece of text, so a list is written as JSON.
    refused(
        with(json!({ "args": [["a"]] })),
        "/steps/a/args/0",
        "is given a list",
    );
    refused(
        with(json!({ "args": [{ "a": 1 }] })),
        "/steps/a/args/0",
        "is given a set",
    );
    refused(
        with(json!({ "args": [{ "$function": ["a"] }] })),
        "/steps/a/args/0",
        "is a function",
    );
    refused(
        with(json!({ "args": [{ "$concat": ["x", [1]] }] })),
        "/steps/a/args/0/1",
        "cannot be put in text",
    );

    // Text is text, whatever it is made of.
    accepted(with(json!({
        "env": { "A": { "$concat": ["pr-", reference(&["event", "number"])] } },
    })));
}

#[test]
fn secrets_only_go_where_one_is_asked_for() {
    let with = |fields: Value| plan(job(json!({ "made": made(), "a": step(fields) })));
    let token = json!({ "$secret": { "name": "app", "scope": { "contents": "read" } } });
    let env = json!({ "$secret": { "name": "role", "part": "env" } });

    accepted(with(json!({
        "args": [secret("key"), { "$concat": ["Bearer ", secret("key")] }],
        "env": { "A": token, "B": reference(&["steps", "made", "token"]) },
    })));
    accepted(with(json!({ "env": env })));

    refused(
        with(json!({ "when": { "$eq": [secret("key"), "x"] } })),
        "/steps/a/when",
        "compares a secret",
    );
    refused(
        with(json!({ "network": secret("key") })),
        "/steps/a/network",
        "is given a secret",
    );

    // A value that may be a secret, or that has one inside it, is a secret.
    let either = || json!({ "$pick": [true, secret("key"), "y"] });
    let inside = || json!({ "$toJson": [secret("key")] });

    accepted(with(json!({ "args": [either(), inside()] })));
    refused(
        with(json!({ "when": { "$eq": [either(), "y"] } })),
        "/steps/a/when",
        "compares a secret",
    );
    refused(
        with(json!({ "when": { "$eq": [{ "$at": [[secret("key"), "x"], 0] }, "x"] } })),
        "/steps/a/when",
        "compares a secret",
    );
    refused(
        plan(job(json!({
            "ask": { "kind": "approval", "message": inside() },
        }))),
        "/steps/ask/message",
        "is given a secret",
    );
    refused(
        plan(job(json!({
            "ask": { "kind": "approval", "message": secret("key") },
        }))),
        "/steps/ask/message",
        "is given a secret",
    );

    refused(
        with(json!({ "args": [secret("app")] })),
        "/steps/a/args/0",
        "a token of one scope",
    );
    refused(
        with(json!({ "args": [secret("role")] })),
        "/steps/a/args/0",
        "is given its `env`",
    );
    refused(
        with(json!({ "args": [{ "$secret": { "name": "key", "part": "env" } }] })),
        "/steps/a/args/0",
        "is not a role",
    );
    refused(
        with(
            json!({ "args": [{ "$secret": { "name": "key", "scope": { "contents": "read" } } }] }),
        ),
        "/steps/a/args/0",
        "is not an app",
    );
    refused(
        with(json!({ "args": [secret("nope")] })),
        "/steps/a/args/0",
        "no project declares it",
    );

    let mut twice = plan(job(json!({})));
    twice["projects"]["/other"] = json!({ "secrets": { "key": { "kind": "raw", "vault": "k" } } });
    refused(twice, "/secrets/key", "is declared by another project too");
}

#[test]
fn a_job_has_one_trigger() {
    let on = |on: Value, with: Value| plan(job_with(json!({}), over(json!({ "on": on }), with)));

    accepted(on(
        json!({ "push": { "branches": ["main", "release/.*"] } }),
        json!({}),
    ));
    accepted(on(
        json!({ "schedule": { "cron": "0 4 * * *" } }),
        json!({}),
    ));

    refused(on(json!({}), json!({})), "/jobs/j/on", "has no trigger");
    refused(
        on(json!({ "push": {}, "dispatch": {} }), json!({})),
        "/jobs/j/on",
        "has 2 triggers",
    );
    refused(
        on(json!({ "tag": { "names": ["v("] } }), json!({})),
        "/on/tag/names/0",
        "is not a regular expression",
    );

    // The gate belongs to a pull request.
    accepted(on(
        json!({ "pullRequest": { "into": ["main"] } }),
        json!({
            "require": [{ "$eq": [reference(&["event", "number"]), 1] }],
            "bypass": ["team:admins"],
        }),
    ));
    refused(
        on(json!({ "push": {} }), json!({ "require": [true] })),
        "/jobs/j/require",
        "no pull request starts this job",
    );
    refused(
        on(json!({ "push": {} }), json!({ "bypass": ["team:admins"] })),
        "/jobs/j/bypass",
        "no pull request starts this job",
    );
    refused(
        on(json!({ "pullRequest": {} }), json!({ "require": [1] })),
        "/jobs/j/require/0",
        "takes a condition",
    );

    // Each trigger hands the job its own event.
    let reads = |on: Value, field: &str| {
        plan(job_with(
            json!({ "a": step(json!({ "args": [reference(&["event", field])] })) }),
            json!({ "on": on }),
        ))
    };

    accepted(reads(json!({ "push": {} }), "before"));
    accepted(reads(json!({ "tag": {} }), "tag"));
    accepted(reads(json!({ "schedule": { "cron": "0 4 * * *" } }), "sha"));
    refused(
        reads(json!({ "push": {} }), "number"),
        "/steps/a/args/0",
        "`event` does not have",
    );
}

#[test]
fn dispatch_fields() {
    let fields = |fields: Value| {
        plan(job_with(
            json!({ "a": step(json!({ "args": [reference(&["event", "version"])] })) }),
            json!({ "on": { "dispatch": { "fields": fields } } }),
        ))
    };

    let shown =
        |with: Value| json!({ "version": over(json!({ "type": { "type": "string" } }), with) });

    accepted(fields(json!({ "version": { "type": "string" } })));
    accepted(fields(shown(json!({
        "default": "1.0.0",
        "pattern": "[0-9]+\\.[0-9]+\\.[0-9]+",
        "help": "The release to roll back to",
        "placeholder": "1.0.0",
    }))));

    refused(
        fields(json!({ "version": { "type": { "type": "int" }, "default": "one" } })),
        "/fields/version/default",
        "takes int",
    );
    refused(
        fields(shown(json!({ "default": "one", "pattern": "[0-9]+" }))),
        "/fields/version/default",
        "does not match",
    );
    refused(
        fields(json!({ "version": { "type": { "type": "int" }, "pattern": "[0-9]+" } })),
        "/fields/version/pattern",
        "is matched against text",
    );
    refused(
        fields(shown(json!({ "pattern": "(" }))),
        "/fields/version/pattern",
        "is not a regular expression",
    );
    refused(
        fields(json!({ "version": { "type": "string" }, "sha": { "type": "string" } })),
        "/fields/sha",
        "is a field every event has",
    );
    refused(
        fields(shown(json!({ "hepl": "x" }))),
        "/fields/version",
        "unknown field `hepl`",
    );
}

#[test]
fn what_a_step_reads_fits_its_when() {
    let with = |when: Value, reads: &[&str]| {
        plan(job(json!({
            "made": made(),
            "other": made(),
            "a": step(json!({ "when": when, "args": [reference(reads)] })),
        })))
    };

    let failed = || reference(&["steps", "made", "failed"]);
    let settled = || reference(&["steps", "made", "settled"]);
    let blocked = || reference(&["steps", "made", "blocked"]);

    accepted(with(failed(), &["steps", "made", "log"]));
    accepted(with(settled(), &["steps", "made", "log"]));
    // A step the condition says nothing about is waited for as usual.
    accepted(with(failed(), &["steps", "other", "id"]));
    accepted(with(
        json!({ "$any": [failed(), blocked()] }),
        &["event", "sha"],
    ));

    refused(
        with(failed(), &["steps", "made", "id"]),
        "/steps/a/args/0",
        "a failed step has none",
    );
    refused(
        with(settled(), &["steps", "made", "id"]),
        "/steps/a/args/0",
        "may not exist",
    );
    refused(
        with(blocked(), &["steps", "made", "log"]),
        "/steps/a/args/0",
        "could not run",
    );
    refused(
        with(
            json!({ "$any": [failed(), reference(&["steps", "other", "failed"])] }),
            &["steps", "made", "log"],
        ),
        "/steps/a/args/0",
        "does not say that the step ran",
    );

    refused(
        with(json!("yes"), &["event", "sha"]),
        "/steps/a/when",
        "takes a condition",
    );
    refused(
        with(reference(&["steps", "made"]), &["event", "sha"]),
        "/steps/a/when",
        "takes a condition",
    );

    // The results of an `each` are there once every element has ended.
    accepted(plan(job(json!({
        "all": {
            "kind": "each",
            "over": ["a"],
            "body": { "key": reference(&["item"]), "do": step(json!({})) },
        },
        "a": step(json!({
            "when": reference(&["steps", "all", "settled"]),
            "args": [{ "$toJson": reference(&["steps", "all", "results"]) }],
        })),
    }))));
}

/// A command that runs `sh`, with the fields of `with`.
fn command(with: Value) -> Value {
    over(json!({ "run": { "x86_64-linux": "sh" } }), with)
}

#[test]
fn resources() {
    let resource = |with: Value| {
        plan(job(json!({
            "r": over(json!({
                "kind": "resource",
                "out": { "id": { "type": "int" }, "url": { "type": "string" } },
                "secretOut": { "token": { "type": "string" } },
                "create": command(json!({})),
            }), with),
            "a": step(json!({ "args": [reference(&["steps", "r", "url"])] })),
        })))
    };

    let later = |reads: &str| command(json!({ "args": [reference(&["prev", reads])] }));

    accepted(resource(json!({
        "ttl": "72h",
        "update": later("id"),
        "destroy": command(json!({
            "args": [reference(&["prev", "id"])],
            "env": { "T": reference(&["prev", "token"]) },
        })),
    })));

    refused(
        resource(json!({ "destroy": later("nope") })),
        "/steps/r/destroy/args/0",
        "`prev` does not have",
    );
    // `prev` is what the resource declares, which `create` and `update`
    // both write.
    refused(
        resource(json!({ "out": {}, "secretOut": {}, "update": later("id") })),
        "/steps/r/update/args/0",
        "`prev` does not have",
    );
    // A command is a program, and not a step of its own.
    refused(
        resource(json!({ "create": step(json!({})) })),
        "/steps/r",
        "unknown field `kind`",
    );
    refused(
        plan(job(
            json!({ "a": step(json!({ "args": [reference(&["prev", "id"])] })) }),
        )),
        "/steps/a/args/0",
        "reads `prev`",
    );
    refused(
        resource(json!({ "systems": ["riscv64-linux"] })),
        "/steps/r/systems/0",
        "is not a system the plan runs on",
    );

    // A resource is tied to its pull request by what the event says.
    let state = |is: &str| json!({ "when": { "$is": [reference(&["event", "state"]), is] } });

    accepted(resource(state("open")));
    refused(
        resource(state("gone")),
        "/steps/r/when",
        "is `gone`, which it never is",
    );
}

#[test]
fn commands_on_one_machine() {
    let together = |commands: Value, out: Value| {
        plan(job(json!({
            "t": { "kind": "together", "commands": commands, "out": out },
            "a": step(json!({ "args": [reference(&["steps", "t", "commit"])] })),
        })))
    };

    let commit = || json!({ "commit": { "type": "string" } });
    let inner = || {
        json!([
            command(json!({ "env": { "GH_TOKEN": secret("key") } })),
            command(json!({ "id": "edit", "out": commit() })),
        ])
    };
    let reads = |path: &[&str]| json!({ "commit": reference(path) });

    accepted(together(inner(), reads(&["self", "edit", "commit"])));

    // The steps outside read what `out` names, and nothing inside.
    refused(
        together(inner(), json!({})),
        "/steps/a/args/0",
        "the step `t` does not have",
    );
    refused(
        together(inner(), reads(&["self", "nope", "commit"])),
        "/steps/t/out/commit",
        "reads the step `nope`",
    );
    // A command has its outputs, and nothing a step has.
    refused(
        together(inner(), reads(&["self", "edit"])),
        "/steps/t/out/commit",
        "reads the command `edit` whole",
    );
    refused(
        together(inner(), reads(&["self", "edit", "log"])),
        "/steps/t/out/commit",
        "does not have",
    );

    // A command reads only the ones before it.
    refused(
        together(
            json!([
                command(json!({ "id": "push", "args": [reference(&["self", "edit", "commit"])] })),
                command(json!({ "id": "edit", "out": commit() })),
            ]),
            json!({}),
        ),
        "/steps/t/commands/0/args/0",
        "reads `edit`, which runs after this command",
    );
    refused(
        together(
            json!([command(json!({
                "id": "edit",
                "args": [reference(&["self", "edit", "commit"])],
                "out": commit(),
            }))]),
            json!({}),
        ),
        "/steps/t/commands/0/args/0",
        "reads itself",
    );
    refused(
        together(
            json!([
                command(json!({ "id": "edit" })),
                command(json!({ "id": "edit" }))
            ]),
            json!({}),
        ),
        "/steps/t/commands/1/id",
        "is the id of a command before this one too",
    );
    refused(
        together(json!([command(json!({ "out": commit() }))]), json!({})),
        "/steps/t/commands/0/out",
        "is on a command with no `id`",
    );
    refused(
        together(json!([step(json!({}))]), json!({})),
        "/steps/t",
        "unknown field `kind`",
    );

    // An output read from a command that can be skipped may be missing,
    // and so may one read from a command that reads such a command.
    let typed = |commands: Value| {
        let mut typed = together(commands, reads(&["self", "push", "commit"]));
        let steps = &mut typed["projects"]["/"]["jobs"]["j"]["steps"];
        steps["a"] = step(json!({ "network": reference(&["steps", "t", "commit"]) }));

        typed
    };
    let edit = |with: Value| over(command(json!({ "id": "edit", "out": commit() })), with);
    let push = |with: Value| over(command(json!({ "id": "push", "out": commit() })), with);
    let condition = || json!({ "when": { "$is": [reference(&["event", "state"]), "open"] } });
    let reads_edit = || json!({ "args": [reference(&["self", "edit", "commit"])] });

    refused(
        typed(json!([edit(json!({})), push(json!({}))])),
        "/steps/a/network",
        "is given string",
    );
    refused(
        typed(json!([edit(json!({})), push(condition())])),
        "/steps/a/network",
        "is given string or nothing",
    );
    refused(
        typed(json!([edit(condition()), push(reads_edit())])),
        "/steps/a/network",
        "is given string or nothing",
    );
    // `always` changes when a command runs, and not what it has.
    refused(
        typed(json!([
            edit(json!({})),
            push(over(reads_edit(), json!({ "always": true })))
        ])),
        "/steps/a/network",
        "is given string",
    );
}

#[test]
fn a_step_for_each_element() {
    let crates = || {
        step(json!({ "out": { "list": {
            "type": "list",
            "of": { "type": "record", "fields": {
                "name": { "type": "string" },
                "deps": { "type": "list", "of": { "type": "string" } },
            } },
        } } }))
    };

    let each = |over: Value, body: Value| {
        plan(job(json!({
            "crates": crates(),
            "all": { "kind": "each", "over": over, "body": body },
        })))
    };

    let list = || reference(&["steps", "crates", "list"]);
    let body = |args: Value| {
        json!({
            "key": reference(&["item", "name"]),
            "after": reference(&["item", "deps"]),
            "do": step(json!({ "args": args })),
        })
    };

    accepted(each(list(), body(json!([reference(&["item", "name"])]))));
    refused(
        each(list(), body(json!([reference(&["item", "nope"])]))),
        "/steps/all/body/do/args/0",
        "`item` does not have",
    );
    refused(
        each(reference(&["event", "number"]), body(json!([]))),
        "/steps/all/over",
        "takes a list",
    );
    refused(
        each(
            list(),
            json!({ "key": reference(&["item", "deps"]), "do": step(json!({})) }),
        ),
        "/steps/all/body/key",
        "takes string",
    );
    refused(
        each(list(), json!({ "key": "k", "do": { "kind": "approval" } })),
        "/steps/all/body/do",
        "which an `each` cannot make",
    );

    // The element of a list made with `map` is what the function returned.
    accepted(each(
        json!({ "$map": {
            "of": list(),
            "as": "element/1",
            "to": { "id": reference(&["element/1", "name"]) },
        } }),
        json!({
            "key": reference(&["item", "id"]),
            "do": step(json!({ "args": [reference(&["item", "id"])] })),
        }),
    ));

    // An `each` inside another reads its own element as `item/1`, and the
    // one around it as `item`.
    accepted(each(
        list(),
        json!({
            "key": reference(&["item", "name"]),
            "do": {
                "kind": "each",
                "over": reference(&["item", "deps"]),
                "body": {
                    "key": reference(&["item/1"]),
                    "do": step(json!({
                        "args": [reference(&["item", "name"]), reference(&["item/1"])],
                    })),
                },
            },
        }),
    ));
}

#[test]
fn following_a_step() {
    let follow = |of: Value, resource: Value| {
        plan(job(json!({
            "made": made(),
            "other": made(),
            "f": { "kind": "follow", "of": of, "resource": resource },
        })))
    };

    let site = || reference(&["steps", "made"]);
    let comment = |body: Value, with: Value| {
        over(
            json!({ "kind": "resource", "create": command(json!({ "args": [body] })) }),
            with,
        )
    };

    let matched = |arms: Value| json!({ "$match": { "of": reference(&["state"]), "as": "arm/1", "arms": arms } });
    let is = |state: &str| json!({ "when": { "$is": [reference(&["state"]), state] } });
    let every = || {
        json!({
            "pending": "queued",
            "running": { "$concat": ["at ", reference(&["arm/1", "log"])] },
            "success": { "$concat": ["up ", reference(&["arm/1", "url"])] },
            "failed": reference(&["arm/1", "log"]),
            "skipped": "",
            "blocked": "",
            "expired": reference(&["arm/1", "url"]),
        })
    };

    accepted(follow(site(), comment(matched(every()), json!({}))));

    // A match that leaves a state out is optional, which an argument takes
    // and a condition does not.
    let running = || matched(json!({ "running": reference(&["arm/1", "log"]) }));

    accepted(follow(site(), comment(running(), is("running"))));
    refused(
        follow(
            site(),
            comment(
                json!("x"),
                json!({ "when": matched(json!({ "running": true })) }),
            ),
        ),
        "/steps/f/resource/when",
        "is given bool or nothing",
    );

    // Each arm is handed only what the step has in that state.
    let arm = |name: &str, reads: &str| {
        comment(
            matched(json!({ name: reference(&["arm/1", reads]) })),
            json!({}),
        )
    };

    refused(
        follow(site(), arm("failed", "url")),
        "/arms/failed",
        "the arm does not have",
    );
    refused(
        follow(site(), arm("success", "token")),
        "/arms/success",
        "the arm does not have",
    );
    refused(
        follow(
            site(),
            comment(reference(&["state", "success", "url"]), json!({})),
        ),
        "/steps/f/resource/create/args/0",
        "which only a `match` hands over",
    );
    refused(
        follow(site(), comment(matched(json!({ "done": "x" })), json!({}))),
        "/arms/done",
        "is no arm of",
    );
    refused(
        follow(site(), comment(json!("x"), is("done"))),
        "/steps/f/resource/when",
        "is `done`, which it never is",
    );

    refused(
        follow(
            reference(&["event", "number"]),
            comment(json!("x"), json!({})),
        ),
        "/steps/f/of",
        "takes a step",
    );
    refused(
        follow(site(), step(json!({}))),
        "/steps/f/resource",
        "takes a `resource`",
    );

    // Several steps are followed by name.
    accepted(follow(
        json!({ "web": site(), "api": reference(&["steps", "other"]) }),
        comment(
            json!({ "$match": {
                "of": reference(&["state", "api"]),
                "as": "arm/1",
                "arms": { "success": reference(&["arm/1", "url"]) },
            } }),
            json!({ "when": { "$is": [reference(&["state", "web"]), "success"] } }),
        ),
    ));

    // What a follower made is read like any resource.
    let mut read = follow(site(), comment(json!("x"), json!({})));
    let steps = &mut read["projects"]["/"]["jobs"]["j"]["steps"];
    steps["f"]["resource"]["out"] = json!({ "id": { "type": "int" } });
    steps["a"] = step(json!({ "args": [reference(&["steps", "f", "id"])] }));
    accepted(read);
}

#[test]
fn operators() {
    let with = |out: Value, args: Value| {
        plan(job(json!({
            "made": step(json!({ "out": out })),
            "a": step(json!({ "args": args })),
        })))
    };

    let list = json!({ "list": {
        "type": "list",
        "of": { "type": "record", "fields": { "name": { "type": "string" } } },
    } });
    let names = || reference(&["steps", "made", "list"]);
    let name = |element: &str| reference(&[element, "name"]);
    let mapped =
        || json!({ "$map": { "of": names(), "as": "element/1", "to": name("element/1") } });

    accepted(with(
        list.clone(),
        json!([
            { "$toJson": mapped() },
            { "$length": names() },
            { "$at": [mapped(), 0] },
            // A list is any list: one a step returned, one made of
            // another, or one that is written down.
            { "$toJson": { "$map": {
                "of": { "$filter": { "of": names(), "as": "element/1", "to": { "$eq": [name("element/1"), "a"] } } },
                "as": "element/1",
                "to": name("element/1"),
            } } },
            { "$toJson": { "$map": {
                "of": mapped(),
                "as": "element/2",
                "to": { "$concat": ["crate ", reference(&["element/2"])] },
            } } },
            { "$toJson": { "$map": { "of": ["a"], "as": "element/1", "to": reference(&["element/1"]) } } },
            // A `map` inside another reads the element of both.
            { "$toJson": { "$map": {
                "of": names(),
                "as": "element/2",
                "to": { "$map": {
                    "of": names(),
                    "as": "element/1",
                    "to": { "$concat": [name("element/2"), "-", name("element/1")] },
                } },
            } } },
        ]),
    ));
    refused(
        with(list.clone(), json!([name("element/1")])),
        "/steps/a/args/0",
        "reads `element/1`, which is not known here",
    );
    refused(
        with(
            list.clone(),
            json!([{ "$toJson": { "$map": { "of": names(), "as": "element/1", "to": reference(&["element/1", "nope"]) } } }]),
        ),
        "/steps/a/args/0",
        "the element does not have",
    );
    refused(
        with(
            list,
            json!([{ "$length": reference(&["event", "number"]) }]),
        ),
        "/steps/a/args/0",
        "takes the length of int",
    );

    let kind = || json!({ "type": "union", "arms": { "ok": { "type": "string" }, "err": { "type": "int" } } });
    let scalars = json!({
        "text": { "type": "string" },
        "count": { "type": "number" },
        "kind": kind(),
        "tags": { "type": "list", "of": { "type": "enum", "values": ["a", "b"] } },
        "maybe": { "type": "optional", "of": { "type": "string" } },
    });
    let made = |name: &str| reference(&["steps", "made", name]);
    let arm = || reference(&["arm/1"]);

    accepted(with(
        scalars.clone(),
        json!([
            { "$pick": [{ "$gt": [made("count"), 1] }, "many", "one"] },
            { "$pick": [{ "$gt": [made("count"), 0.5] }, "some", "none"] },
            { "$parseNumber": made("text") },
            { "$pick": [{ "$parseBool": made("text") }, 1, 2] },
            { "$pick": [{ "$contains": [["a", "b"], made("text")] }, "in", "out"] },
            // A list of a few fixed values is asked for one of them as text.
            { "$pick": [{ "$contains": [made("tags"), "a"] }, "in", "out"] },
            // A secret that may be missing is an argument like any other.
            { "$match": { "of": made("kind"), "as": "arm/1", "arms": { "ok": secret("key") } } },
            { "$pick": [
                { "$all": [
                    { "$is": [made("kind"), "ok"] },
                    { "$not": { "$matches": [made("text"), "a+"] } },
                ] },
                "x",
                "y",
            ] },
            { "$match": { "of": made("kind"), "as": "arm/1", "arms": {
                "ok": arm(),
                "err": { "$concat": ["error ", arm()] },
            } } },
            // What is matched is any union, as one read back from JSON is.
            { "$match": {
                "of": { "$fromJson": { "type": kind(), "text": made("text") } },
                "as": "arm/1",
                "arms": { "ok": arm() },
            } },
            // A value that may be missing is left out of the arguments.
            made("maybe"),
            { "$match": { "of": made("maybe"), "as": "arm/1", "arms": { "some": arm() } } },
        ]),
    ));
    accepted(with(
        scalars.clone(),
        json!([{ "$toJson": { "$fromJson": {
            "type": { "type": "list", "of": { "type": "int" } },
            "text": made("text"),
        } } }]),
    ));

    refused(
        with(scalars.clone(), json!([{ "$pick": [made("text"), 1, 2] }])),
        "/steps/a/args/0",
        "takes a condition",
    );
    refused(
        with(
            scalars.clone(),
            json!([{ "$pick": [{ "$contains": [["a", "b"], 1] }, "in", "out"] }]),
        ),
        "/steps/a/args/0",
        "looks for int in a list of string",
    );
    refused(
        with(scalars.clone(), json!([made("kind")])),
        "/steps/a/args/0",
        "is given a union",
    );
    refused(
        with(scalars.clone(), json!([{ "$gt": [made("text"), 1] }])),
        "/steps/a/args/0",
        "takes number",
    );
    refused(
        with(
            scalars,
            json!([{ "$match": { "of": made("text"), "as": "arm/1", "arms": {} } }]),
        ),
        "/steps/a/args/0",
        "which has no arms",
    );
}

#[test]
fn a_value_for_each_system() {
    let build = |system: &str| json!({ "$build": { "drv": "/nix/store/a.drv", "name": "a", "system": system } });

    let both = |step: Value| {
        let mut plan = plan(job(json!({ "a": step })));
        plan["systems"] = json!(["aarch64-linux", "x86_64-linux"]);

        plan
    };

    let program = |programs: Value| both(json!({ "kind": "step", "run": programs }));
    let each = || json!({ "aarch64-linux": build("aarch64-linux"), "x86_64-linux": build("x86_64-linux") });

    accepted(program(each()));
    refused(
        program(json!({ "x86_64-linux": build("x86_64-linux") })),
        "/steps/a/run",
        "has no program for `aarch64-linux`",
    );
    refused(
        program(json!({ "aarch64-linux": "sh", "x86_64-linux": "sh", "riscv64-linux": "sh" })),
        "/steps/a/run/riscv64-linux",
        "is not a system the plan runs on",
    );
    refused(
        program(json!({ "aarch64-linux": 1, "x86_64-linux": "sh" })),
        "/steps/a/run/aarch64-linux",
        "takes path",
    );

    // A step that names its systems has a program for each of those.
    let only = |systems: Value, programs: Value| {
        both(json!({ "kind": "step", "systems": systems, "run": programs }))
    };

    accepted(only(
        json!(["x86_64-linux"]),
        json!({ "x86_64-linux": "sh" }),
    ));
    refused(
        only(json!(["x86_64-linux"]), each()),
        "/steps/a/run/aarch64-linux",
        "is not a system the step runs on",
    );
    refused(
        only(json!(["x86_64-linux"]), json!({})),
        "/steps/a/run",
        "has no program for `x86_64-linux`, which the step runs on",
    );
    refused(
        only(json!(["riscv64-linux"]), json!({ "riscv64-linux": "sh" })),
        "/steps/a/systems/0",
        "is not a system the plan runs on",
    );

    // A build a project refers to is of one system, whichever machine reads it.
    let mut reports = job(json!({}));
    reports["coverage"] = json!({ "reports": {
        "one": build("x86_64-linux"),
        "each": [build("aarch64-linux"), build("x86_64-linux")],
    } });
    accepted(plan(reports));

    let mut reports = job(json!({}));
    reports["coverage"] = json!({ "reports": { "each": [build("x86_64-linux"), 1] } });
    refused(plan(reports), "/coverage/reports/each/1", "takes path");
}

#[test]
fn a_problem_is_shown_where_it_was_written() {
    let mut plan = plan(job(json!({ "a": step(json!({ "network": "yes" })) })));
    plan["sources"] = json!({ "/projects/~1/jobs/j/steps/a": "mod.nix:12:5" });

    let problems = crate::read(&plan).unwrap_err();

    assert_eq!(
        problems[0].show(&plan),
        "`projects./.jobs.j.steps.a.network` takes bool, and is given string\n  at mod.nix:12:5"
    );
}
