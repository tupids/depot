//! References, and the types of values, conditions, operators and per-system values.

use super::*;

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
    refused(reads(&["steps", "made"]), "/steps/a/args/0", "got a step");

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
        "expected a boolean, got `yes` (string)",
    );
    refused(
        with(json!({ "args": "a" })),
        "/steps/a/args",
        "expected a list",
    );
    refused(
        with(json!({ "env": { "A": [1] } })),
        "/steps/a/env/A",
        "got a list",
    );
    // An argument is one piece of text, so a list is written as JSON.
    refused(
        with(json!({ "args": [["a"]] })),
        "/steps/a/args/0",
        "got a list",
    );
    refused(
        with(json!({ "args": [{ "a": 1 }] })),
        "/steps/a/args/0",
        "got a set",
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
        "expected a condition",
    );
    refused(
        with(reference(&["steps", "made"]), &["event", "sha"]),
        "/steps/a/when",
        "expected a condition",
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
        "expected a condition",
    );
    refused(
        with(
            scalars.clone(),
            json!([{ "$pick": [{ "$contains": [["a", "b"], 1] }, "in", "out"] }]),
        ),
        "/steps/a/args/0",
        "looks for integer in a list of string",
    );
    refused(
        with(scalars.clone(), json!([made("kind")])),
        "/steps/a/args/0",
        "got a union",
    );
    refused(
        with(scalars.clone(), json!([{ "$gt": [made("text"), 1] }])),
        "/steps/a/args/0",
        "expected a number",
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
        "expected a path",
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
    refused(plan(reports), "/coverage/reports/each/1", "expected a path");
}
