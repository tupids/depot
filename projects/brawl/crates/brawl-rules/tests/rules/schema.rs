//! The plan fits its schema, and a problem is shown where it was written.

use super::*;

#[test]
fn reads_a_plan() {
    let read = brawl_rules::read(&plan(job(
        json!({ "a": step(json!({ "args": ["a", 1, true] })) }),
    )))
    .unwrap();

    assert!(read.projects["/"].0.jobs["j"].steps.0.0.contains_key("a"));
}

#[test]
fn a_plan_fits_the_schema() {
    refused(
        plan(job(json!({ "a": step(json!({ "netwrok": true })) }))),
        "/steps/a/netwrok",
        "expected one of `network`, `rerun`, `args`, `env`, `out`, or 6 more, got `netwrok` (did you mean `network`?)",
    );

    refused(
        plan(job(json!({ "a": { "kind": "stepp" } }))),
        "/steps/a/kind expected one of `step`,",
        "",
    );

    refused(
        plan(job(
            json!({ "a": step(json!({ "args": [{ "$reff": ["event"] }] })) }),
        )),
        "/steps/a/args/0/$reff",
        "expected one of brawl's values, got `$reff`",
    );

    let mut old = plan(job(json!({})));
    old["version"] = json!(1);
    refused(old, "/version", "expected `3`, got `1`");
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

    let schema = brawl_rules::schema().to_value();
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
fn a_problem_is_shown_where_it_was_written() {
    let mut plan = plan(job(json!({ "a": step(json!({ "network": "yes" })) })));
    plan["sources"] = json!({
        "/projects/~1/jobs/j/steps/a": {
            "file": "mod.nix",
            "line": 12,
            "column": 5,
        },
    });

    let problems = brawl_rules::read(&plan).unwrap_err();

    assert_eq!(
        problems[0].show(&plan),
        "`projects.\"/\".jobs.j.steps.a.network`: expected a boolean, got `yes` (string)\n  at mod.nix:12:5"
    );
    assert_eq!(
        problems[0].short(),
        "`network`: expected a boolean, got `yes` (string)"
    );
    assert_eq!(
        problems[0].context().as_deref(),
        Some("in project `/`, job `j`, step `a`")
    );

    // A part a helper made in its own file is followed to where the helper was called.
    let place = |file: &str, line: usize| json!({ "file": file, "line": line, "column": 1 });
    let mut helped = plan.clone();
    helped["sources"] = json!({
        "/projects/~1/jobs/j/steps/a/network": place("helper.nix", 4),
        "/projects/~1/jobs/j/steps/a": place("mod.nix", 9),
        "/projects/~1/jobs/j": place("mod.nix", 2),
    });
    let chain: Vec<(String, usize, String)> = problems[0]
        .places(&helped)
        .into_iter()
        .map(|placed| (placed.place.file.clone(), placed.place.line, placed.role()))
        .collect();
    assert_eq!(
        chain,
        [
            ("helper.nix".to_owned(), 4, "used here".to_owned()),
            ("mod.nix".to_owned(), 9, "declared inside step".to_owned()),
        ]
    );
}
