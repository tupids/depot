//! The step graph a plan is lowered into.

use super::*;

#[test]
fn needs_are_what_a_step_reads() {
    let made = graph(&secret_flow(HASH_A, HASH_A));
    let steps = &made.projects["/"].jobs["j"].steps;

    assert_eq!(steps["apply"].needs, ["plan".to_owned()].into());
    assert!(steps["plan"].needs.is_empty());
    assert_eq!(steps["apply"].kind, "step");
}

#[test]
fn secrets_are_traced_to_their_vault() {
    use brawl_rules::graph::UsageSource;
    use brawl_rules::plan::Vault;

    let made = graph(&secret_flow(HASH_A, HASH_A));
    let steps = &made.projects["/"].jobs["j"].steps;

    let apply: Vec<&UsageSource> = steps["apply"]
        .usages
        .iter()
        .map(|usage| &usage.source)
        .collect();
    assert_eq!(apply.len(), 2);
    assert!(apply.iter().any(|source| matches!(
        source,
        UsageSource::Output { step, field, from }
            if step == "plan" && field == "file" && from.len() == 1 && from[0].key == "a"
    )));
    assert!(apply.iter().any(|source| matches!(
        source,
        UsageSource::Vault { vault: Vault::Custom { name }, key, .. } if name == "prod" && key == "r"
    )));

    // A resource reading its own secret output names no other step.
    let comment = &steps["comment"].usages;
    assert_eq!(comment.len(), 1);
    assert_eq!(comment[0].program, "/destroy");
    assert!(matches!(&comment[0].source, UsageSource::Output { step, .. } if step.is_empty()));

    // The app is in the repository's vault, so it is listed at the root with its two usages: the
    // step it is handed to, and the step that reads what that one wrote.
    let app = made
        .secrets
        .iter()
        .find(|secret| secret.key == "a")
        .unwrap();
    assert_eq!(app.kind, "githubApp");
    let users: BTreeSet<&str> = app.usages.iter().map(|used| used.step.as_str()).collect();
    assert_eq!(users, ["apply", "plan"].into());
    assert!(made.projects["/"].secrets.is_empty());
}

#[test]
fn project_secrets_stay_in_their_project() {
    let made = graph(&plan(job(json!({
        "a": step(json!({ "args": [secret("key")] })),
    }))));

    assert_eq!(made.projects["/"].secrets.len(), 1);
    assert_eq!(made.projects["/"].secrets[0].key, "k");
    assert!(made.secrets.is_empty());
}

#[test]
fn one_repo_secret_for_every_project() {
    let mut two = plan(job(
        json!({ "a": step(json!({ "env": { "T": secret_app() } })) }),
    ));
    two["projects"]["/other"] = job(json!({ "b": step(json!({ "env": { "T": secret_app() } })) }));
    let made = graph(&two);

    assert_eq!(made.secrets.len(), 1);
    let projects: BTreeSet<&str> = made.secrets[0]
        .usages
        .iter()
        .map(|used| used.project.as_str())
        .collect();
    assert_eq!(projects, ["/", "/other"].into());
}

fn secret_app() -> Value {
    json!({ "$secret": { "name": "app", "scope": { "contents": "read" } } })
}

#[test]
fn hashes_follow_what_changed() {
    let first = graph(&secret_flow(HASH_A, HASH_A));
    let data = graph(&secret_flow(HASH_A, HASH_B));
    let built = graph(&secret_flow(HASH_B, HASH_A));
    let plan_of = |graph: &brawl_rules::graph::Graph| {
        let node = &graph.projects["/"].jobs["j"].steps["plan"];

        (node.definition.clone(), node.usages[0].hash.clone())
    };

    // A new build of data changes the step and not what runs with the secret.
    assert_ne!(plan_of(&first).0, plan_of(&data).0);
    assert_eq!(plan_of(&first).1, plan_of(&data).1);

    // A new build of the program changes the step and what runs with the secret.
    assert_ne!(plan_of(&first).0, plan_of(&built).0);
    assert_ne!(plan_of(&first).1, plan_of(&built).1);
}

#[test]
fn needs_reach_into_each_and_follow() {
    let made = graph(&plan(job(json!({
        "list": step(json!({ "out": { "names": { "type": "list", "of": { "type": "string" } } } })),
        "site": made(),
        "all": {
            "kind": "each",
            "over": reference(&["steps", "list", "names"]),
            "body": {
                "key": reference(&["item"]),
                "do": step(json!({ "args": [reference(&["item"])] })),
            },
        },
        "notice": {
            "kind": "follow",
            "of": reference(&["steps", "site"]),
            "resource": { "kind": "resource", "create": command(json!({})) },
        },
    }))));
    let steps = &made.projects["/"].jobs["j"].steps;

    assert_eq!(steps["all"].needs, ["list".to_owned()].into());
    assert_eq!(steps["notice"].needs, ["site".to_owned()].into());
    assert_eq!(steps["notice"].kind, "follow");
}
