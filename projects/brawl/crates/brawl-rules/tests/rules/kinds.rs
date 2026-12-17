//! Resources, commands on one machine, `each` and `follow`.

use super::*;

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
        "expected one of `",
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
        "/steps/t/commands/0/kind",
        "or 4 more, got `kind`",
    );

    // An output read from a command that can be skipped may be missing,
    // and so may one read from a command that reads such a command.
    let typed = |commands: Value| {
        let mut typed = together(commands, reads(&["self", "push", "commit"]));
        let steps = &mut typed["projects"]["/"]["jobs"]["j"]["steps"];
        steps["a"] = step(json!({ "when": reference(&["steps", "t", "commit"]) }));

        typed
    };
    let edit = |with: Value| over(command(json!({ "id": "edit", "out": commit() })), with);
    let push = |with: Value| over(command(json!({ "id": "push", "out": commit() })), with);
    let condition = || json!({ "when": { "$is": [reference(&["event", "state"]), "open"] } });
    let reads_edit = || json!({ "args": [reference(&["self", "edit", "commit"])] });

    refused(
        typed(json!([edit(json!({})), push(json!({}))])),
        "/steps/a/when",
        "got a string",
    );
    refused(
        typed(json!([edit(json!({})), push(condition())])),
        "/steps/a/when",
        "got a string or nothing",
    );
    refused(
        typed(json!([edit(condition()), push(reads_edit())])),
        "/steps/a/when",
        "got a string or nothing",
    );
    // `always` changes when a command runs, and not what it has.
    refused(
        typed(json!([
            edit(json!({})),
            push(over(reads_edit(), json!({ "always": true })))
        ])),
        "/steps/a/when",
        "got a string",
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
        "expected a list",
    );
    refused(
        each(
            list(),
            json!({ "key": reference(&["item", "deps"]), "do": step(json!({})) }),
        ),
        "/steps/all/body/key",
        "expected a string",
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
        "got a boolean or nothing",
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
        "expected a step",
    );
    refused(
        follow(site(), step(json!({}))),
        "/steps/f/resource",
        "expected a `resource`",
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
