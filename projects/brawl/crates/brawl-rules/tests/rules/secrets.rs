//! Where a secret can go.

use super::*;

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

    // A part that does not fit the schema is named exactly, by what is wrong with it.
    let scoped = |scope: Value| {
        with(json!({ "env": { "A": { "$secret": { "name": "app", "scope": scope } } } }))
    };
    refused(
        scoped(json!({ "contents": "write2" })),
        "/steps/a/env/A/$secret/scope/contents expected `read` or `write`, got `write2`",
        "",
    );
    refused(
        scoped(json!({ "contentz": "read" })),
        "/steps/a/env/A/$secret/scope/contentz expected one of `contents`, `checks`, `secrets`, `actions`, `deployments`, or 17 more, got `contentz` (did you mean `contents`?)",
        "",
    );
    refused(
        scoped(json!({ "contents": { "$concat": ["wr", "ite"] } })),
        "/scope/contents expected static `read` or `write`, got a dynamic value",
        "",
    );
    // Every problem is reported, also several in one step.
    let found = problems(&with(
        json!({ "network": 1, "rerun": "yes", "netwrok": true }),
    ));
    assert_eq!(found.len(), 3, "{found:#?}");

    // Whether a step has the network is written out, so its approval and its plan say it.
    refused(
        with(json!({ "network": reference(&["steps", "made", "token"]) })),
        "/steps/a/network expected static boolean, got",
        "",
    );
    refused(
        with(json!({ "netwrok": true })),
        "/steps/a/netwrok expected one of `network`,",
        "",
    );
    refused(
        with(json!({ "args": [{ "$reff": ["event", "number"] }] })),
        "/steps/a/args/0/$reff expected one of brawl's values, got `$reff`",
        "",
    );

    refused(
        with(json!({ "when": { "$eq": [secret("key"), "x"] } })),
        "/steps/a/when",
        "compares a secret",
    );
    refused(
        with(json!({ "network": secret("key") })),
        "/steps/a/network",
        "expected static boolean, got",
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
        "got a secret",
    );
    refused(
        plan(job(json!({
            "ask": { "kind": "approval", "message": secret("key") },
        }))),
        "/steps/ask/message",
        "got a secret",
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
        "this project does not declare",
    );

    // A name is the project's own, so another project can give the same key one too, and
    // cannot use this project's.
    let mut two = plan(job(
        json!({ "a": step(json!({ "args": [secret("theirs")] })) }),
    ));
    two["projects"]["/other"] = json!({ "secrets": { "theirs": { "kind": "raw", "key": "k" } } });
    refused(
        two,
        "/projects/~1/jobs/j/steps/a/args/0",
        "this project does not declare",
    );
}
