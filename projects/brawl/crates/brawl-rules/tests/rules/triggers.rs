//! A job's trigger and what its event holds.

use super::*;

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
    // The steps of such a job are not checked against an event, so the trigger is the one
    // problem reported.
    let two = plan(job_with(
        json!({ "a": step(json!({ "args": [reference(&["event", "number"])] })) }),
        json!({ "on": { "push": {}, "pullRequest": {} } }),
    ));
    assert_eq!(problems(&two).len(), 1, "{:#?}", problems(&two));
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
        "expected a condition",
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
        "expected an integer",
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
        "expected one of `",
    );
}
