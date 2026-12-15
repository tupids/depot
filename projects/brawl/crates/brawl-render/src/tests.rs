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

/// A command that runs `sh`, with the fields of `with`.
fn command(with: Value) -> Value {
    over(json!({ "run": { "x86_64-linux": "sh" } }), with)
}

fn secret(name: &str) -> Value {
    json!({ "$secret": { "name": name } })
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

#[test]
fn diffs_show_rules_and_secrets() {
    use crate::diff::{Change, FieldChange, UsageChange, diff, show_diff};

    // A new build of a program is a change of the step, and of the usage of the secret it
    // reaches, to be approved again.
    let first = graph(&secret_flow(HASH_A, HASH_A));
    let built = diff(&first, &graph(&secret_flow(HASH_B, HASH_A)));
    let rebuilt = &built.projects["/"].steps[0];
    assert_eq!(rebuilt.step, "plan");
    assert_eq!(rebuilt.changes[0].path, "/run/x86_64-linux");
    assert_eq!(built.secrets.len(), 1);
    assert_eq!(built.secrets[0].usages[0].change, UsageChange::Changed);
    assert_eq!(built.secrets[0].usages[0].used.step, "plan");

    // A new scope is a change of the same usage, to be approved again.
    let scoped = serde_json::to_string(&secret_flow(HASH_A, HASH_A))
        .unwrap()
        .replace("\"contents\":\"read\"", "\"contents\":\"write\"");
    let scoped = diff(&first, &graph(&serde_json::from_str(&scoped).unwrap()));
    let changes: Vec<UsageChange> = scoped.secrets[0]
        .usages
        .iter()
        .map(|used| used.change)
        .collect();
    assert_eq!(changes, [UsageChange::Changed]);

    // A new build of data changes the step and reaches no secret.
    let data = diff(&first, &graph(&secret_flow(HASH_A, HASH_B)));
    assert_eq!(data.projects["/"].steps[0].changes[0].path, "/args/0");
    assert!(data.secrets.is_empty());

    let mut edited = secret_flow(HASH_A, HASH_A);
    edited["projects"]["/"]["jobs"]["j"]["steps"]["apply"]["network"] = json!(true);
    let ci = diff(&first, &graph(&edited));
    assert_eq!(ci.projects["/"].change, Some(Change::Changed));
    assert_eq!(ci.projects["/"].steps[0].change, Change::Changed);
    assert_eq!(
        ci.projects["/"].steps[0].changes,
        [FieldChange {
            path: "/network".to_owned(),
            before: None,
            after: Some(json!(true)),
        }],
    );
    assert_eq!(
        show_diff(&ci),
        "project / (changed)
  step j.apply (changed)
    /network
      + true
secret repo/a
  changed: / j.apply
secret prod/r
  changed: / j.apply
",
    );

    // A project's own rules are compared.
    let mut covered = secret_flow(HASH_A, HASH_A);
    let report =
        |name: &str| json!({ "reports": { "unit": format!("/nix/store/{HASH_A}-cov/{name}") } });
    covered["projects"]["/"]["coverage"] = report("lcov.info");
    let mut renamed = covered.clone();
    renamed["projects"]["/"]["coverage"] = report("lcov.info2");
    let project = &diff(&graph(&covered), &graph(&renamed)).projects["/"];
    assert_eq!(project.change, Some(Change::Changed));
    assert_eq!(project.changes[0].path, "/coverage/reports/unit");

    // Nor is the name a project gives a secret.
    let renamed = serde_json::to_string(&secret_flow(HASH_A, HASH_A))
        .unwrap()
        .replace("\"app\"", "\"github\"");
    let renamed = graph(&serde_json::from_str(&renamed).unwrap());
    assert!(diff(&first, &renamed).projects.is_empty());
    assert!(diff(&first, &renamed).secrets.is_empty());

    // A secret no step uses is no change.
    let mut declared = secret_flow(HASH_A, HASH_A);
    declared["projects"]["/"]["secrets"]["more"] = json!({ "kind": "raw", "key": "m" });
    assert!(diff(&first, &graph(&declared)).projects.is_empty());

    // A job's own rules are compared too.
    let mut gated = secret_flow(HASH_A, HASH_A);
    gated["projects"]["/"]["jobs"]["j"]["bypass"] = json!(["team:admins"]);
    let jobs = &diff(&first, &graph(&gated)).projects["/"].jobs;
    assert_eq!(jobs[0].change, Change::Changed);
    assert_eq!(jobs[0].changes[0].path, "/bypass/0");

    assert!(diff(&first, &first).projects.is_empty());

    // A string with interpolations is one value, shown whole.
    let concat = |text: &str| {
        graph(&plan(job(json!({
            "a": step(json!({ "args": [{ "$concat": [text, reference(&["event", "sha"])] }] })),
        }))))
    };
    let changed = diff(&concat("x"), &concat("y"));
    assert_eq!(
        show_diff(&changed),
        r#"project / (changed)
  step j.a (changed)
    /args/0
      - "x${event.sha}"
      + "y${event.sha}"
"#,
    );
}

#[test]
fn shows_values_as_written() {
    use crate::diff::written;

    let cases = [
        (json!("a ${b}"), r#""a \${b}""#),
        (json!([1, true]), "[ 1 true ]"),
        (reference(&["steps", "my-step", "out"]), "steps.my-step.out"),
        (
            json!({ "$concat": ["#", reference(&["event", "number"]), "!"] }),
            r##""#${event.number}!""##,
        ),
        (
            json!({ "$secret": { "vault": { "kind": "repo" }, "key": "app", "scope": { "issues": "read" } } }),
            r#"secret repo/app { issues = "read"; }"#,
        ),
        (
            json!({ "$secret": { "vault": { "kind": "custom", "name": "prod" }, "key": "r", "part": "env" } }),
            "secret prod/r.env",
        ),
        (
            json!({ "$eq": [reference(&["event", "state"]), "open"] }),
            r#"eq(event.state, "open")"#,
        ),
        (
            json!({ "a": { "$data": "/nix/store/x" } }),
            r#"{ a = data("/nix/store/x"); }"#,
        ),
    ];
    for (value, shown) in cases {
        assert_eq!(written(&value), shown);
    }
}

#[test]
fn draws_the_graph() {
    let made = graph(&plan(job(json!({
        "a": step(json!({ "out": { "x": { "type": "string" } } })),
        "b": step(json!({
            "args": [reference(&["steps", "a", "x"])],
            "env": { "T": secret("key") },
        })),
    }))));

    assert_eq!(
        crate::draw::render(&made, &crate::draw::Mermaid),
        r#"flowchart LR
  subgraph p0["/"]
    subgraph p0j0["j"]
      t1(["pullRequest · trigger"])
      n2["a · step"]
      n3["b · step"]
      s4[/"secret · project/k"/]
      t1 --> n2
      n2 --> n3
      s4 -.-> n3
    end
  end
"#
    );
    assert_eq!(
        crate::draw::render(&made, &crate::draw::Dot),
        r#"digraph brawl {
  rankdir=LR;
  subgraph cluster_p0 {
    label="/";
    subgraph cluster_p0j0 {
      label="j";
      t1 [label="pullRequest · trigger", shape=oval];
      n2 [label="a · step", shape=box];
      n3 [label="b · step", shape=box];
      s4 [label="secret · project/k", shape=parallelogram];
      t1 -> n2;
      n2 -> n3;
      s4 -> n3 [style=dashed];
    }
  }
}
"#
    );

    assert_eq!(
        crate::draw::render(&made, &crate::draw::D2),
        r#"direction: right
"/": {
  "j": {
    t1: "pullRequest · trigger" { shape: oval }
    n2: "a · step"
    n3: "b · step"
    s4: "secret · project/k" { shape: parallelogram }
    t1 -> n2
    n2 -> n3
    s4 -> n3: { style.stroke-dash: 3 }
  }
}
"#
    );

    // A secret output is drawn as a dashed arrow named by its field.
    let flow = crate::draw::render(&graph(&secret_flow(HASH_A, HASH_A)), &crate::draw::Mermaid);
    assert!(flow.contains(r#" -. "secretOut.file" .-> "#), "{flow}");
}

#[test]
fn a_new_build_of_text_is_one_change() {
    use crate::diff::diff;

    let text = |hash: &str| {
        json!({ "$text": {
            "text": format!("/nix/store/{hash}-cov/lcov.info"),
            "builds": [format!("/nix/store/{hash}-cov.drv")],
        } })
    };
    let covered = |hash: &str| {
        let mut covered = secret_flow(HASH_A, HASH_A);
        covered["projects"]["/"]["coverage"] = json!({ "reports": { "unit": text(hash) } });

        graph(&covered)
    };

    // Text that names builds lists them again under `builds`, so it changes once, by its text.
    let changes = &diff(&covered(HASH_A), &covered(HASH_B)).projects["/"].changes;
    let paths: Vec<&str> = changes.iter().map(|change| change.path.as_str()).collect();
    assert_eq!(paths, ["/coverage/reports/unit"]);
}
