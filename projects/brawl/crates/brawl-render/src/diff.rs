//! What changed between two step graphs, as JSON or as text.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use brawl_rules::graph::*;
use brawl_rules::plan::Vault;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::vault_label;

fn child(at: &str, name: &str) -> String {
    format!("{at}/{}", name.replace('~', "~0").replace('/', "~1"))
}

/// What changed between two graphs: the rules and their builds, and the usages of secrets that
/// need approving.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub projects: BTreeMap<String, ProjectDiff>,
    /// Usages of the secrets of the repository's vault and of custom vaults that changed, which
    /// the owners of each vault approve.
    pub secrets: Vec<SecretDiff>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDiff {
    /// Left out when only usages of secrets changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<Change>,
    /// Every field of the project's own rules, its secrets and `coverage`, that changed.
    pub changes: Vec<FieldChange>,
    /// Jobs whose trigger, lock or merge gates changed.
    pub jobs: Vec<JobDiff>,
    pub steps: Vec<StepDiff>,
    /// Usages of the secrets of the project's own vault that changed.
    pub secrets: Vec<SecretDiff>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepDiff {
    pub job: String,
    pub step: String,
    pub change: Change,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub needs_added: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub needs_removed: BTreeSet<String>,
    /// Every field of the step's rules that changed.
    pub changes: Vec<FieldChange>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobDiff {
    pub job: String,
    pub change: Change,
    /// Every field of the job's rules, other than its steps, that changed.
    pub changes: Vec<FieldChange>,
}

/// One value of the rules that changed, by its JSON pointer inside the part it is in. A value that
/// is new has no `before`, and one that is gone has no `after`.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldChange {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

/// Every value that differs between `before` and `after`, down to the smallest part that does.
fn field_changes(
    before: Option<&Value>,
    after: Option<&Value>,
    at: &str,
    found: &mut Vec<FieldChange>,
) {
    // A build is one change, shown by its derivation.
    if let (Some(old), Some(new)) = (
        before.and_then(|value| value.pointer("/$build/drv")),
        after.and_then(|value| value.pointer("/$build/drv")),
    ) {
        if old != new {
            found.push(FieldChange {
                path: at.to_owned(),
                before: Some(old.clone()),
                after: Some(new.clone()),
            });
        }

        return;
    }

    // Text that names builds lists them again under `builds`, so only its text is compared.
    if let (Some(old), Some(new)) = (
        before.and_then(|value| value.pointer("/$text/text")),
        after.and_then(|value| value.pointer("/$text/text")),
    ) {
        return field_changes(Some(old), Some(new), at, found);
    }

    // One of brawl's own values, such as a string with interpolations, is shown whole, the way
    // it is written.
    let special = |value: Option<&Value>| {
        value.and_then(Value::as_object).is_some_and(|fields| {
            fields.len() == 1 && fields.keys().all(|name| name.starts_with('$'))
        })
    };
    let whole = special(before) || special(after);

    match (before, after) {
        (Some(Value::Object(old)), Some(Value::Object(new))) if !whole => {
            let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
            for name in names {
                field_changes(old.get(name), new.get(name), &child(at, name), found);
            }
        }
        (Some(Value::Array(old)), Some(Value::Array(new))) if !whole => {
            for index in 0..old.len().max(new.len()) {
                field_changes(
                    old.get(index),
                    new.get(index),
                    &format!("{at}/{index}"),
                    found,
                );
            }
        }
        (old, new) if old != new => found.push(FieldChange {
            path: at.to_owned(),
            before: old.cloned(),
            after: new.cloned(),
        }),
        _ => {}
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretDiff {
    pub vault: Vault,
    pub key: String,
    pub usages: Vec<UsageDiff>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDiff {
    pub change: UsageChange,
    #[serde(flatten)]
    pub used: Used,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UsageChange {
    Added,
    Removed,
    Changed,
}

pub fn diff(old: &Graph, new: &Graph) -> Diff {
    let mut found = Diff {
        secrets: secrets_diff(&old.secrets, &new.secrets),
        ..Diff::default()
    };

    let names: BTreeSet<&String> = old.projects.keys().chain(new.projects.keys()).collect();
    for name in names {
        let (before, after) = (old.projects.get(name), new.projects.get(name));
        let (change, changes, jobs, steps, secrets) = match (before, after) {
            (None, Some(_)) => (
                Some(Change::Added),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
            (Some(_), None) => (
                Some(Change::Removed),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
            (Some(before), Some(after)) => {
                let mut changes = Vec::new();
                field_changes(
                    Some(&json!({ "coverage": before.coverage })),
                    Some(&json!({ "coverage": after.coverage })),
                    "",
                    &mut changes,
                );
                let jobs = jobs_diff(before, after);
                let steps = steps_diff(before, after);
                let secrets = secrets_diff(&before.secrets, &after.secrets);
                // A project is changed by what is listed under it, so a new hash alone shows nothing.
                let changed = !(changes.is_empty() && jobs.is_empty() && steps.is_empty());
                if !changed && secrets.is_empty() {
                    continue;
                }

                let change = changed.then_some(Change::Changed);

                (change, changes, jobs, steps, secrets)
            }
            (None, None) => continue,
        };

        found.projects.insert(
            name.clone(),
            ProjectDiff {
                change,
                changes,
                jobs,
                steps,
                secrets,
            },
        );
    }

    found
}

fn all_steps(project: &Project) -> BTreeMap<(String, String), &Node> {
    project
        .jobs
        .iter()
        .flat_map(|(job, rules)| {
            rules
                .steps
                .iter()
                .map(move |(step, node)| ((job.clone(), step.clone()), node))
        })
        .collect()
}

/// A job's own rules, without its steps.
fn job_rules(job: &Job) -> Value {
    json!({ "on": job.on, "lock": job.lock, "require": job.require, "bypass": job.bypass })
}

fn jobs_diff(before: &Project, after: &Project) -> Vec<JobDiff> {
    let names: BTreeSet<&String> = before.jobs.keys().chain(after.jobs.keys()).collect();
    names
        .into_iter()
        .filter_map(|name| {
            let (old, new) = (before.jobs.get(name), after.jobs.get(name));
            let mut changes = Vec::new();
            let change = match (old, new) {
                (None, _) => Change::Added,
                (_, None) => Change::Removed,
                (Some(old), Some(new)) => {
                    let (old, new) = (job_rules(old), job_rules(new));
                    field_changes(Some(&old), Some(&new), "", &mut changes);
                    if changes.is_empty() {
                        return None;
                    }

                    Change::Changed
                }
            };

            Some(JobDiff {
                job: name.clone(),
                change,
                changes,
            })
        })
        .collect()
}

fn steps_diff(before: &Project, after: &Project) -> Vec<StepDiff> {
    let all = all_steps;
    let (before, after) = (all(before), all(after));
    let keys: BTreeSet<&(String, String)> = before.keys().chain(after.keys()).collect();
    keys.into_iter()
        .filter_map(|key| {
            let (old, new) = (before.get(key), after.get(key));
            let change = match (old, new) {
                (None, Some(_)) => Change::Added,
                (Some(_), None) => Change::Removed,
                (Some(old), Some(new)) if old.definition != new.definition => Change::Changed,
                _ => return None,
            };

            let needs =
                |node: Option<&&Node>| node.map(|node| node.needs.clone()).unwrap_or_default();
            let (old_needs, new_needs) = (needs(old), needs(new));
            let mut changes = Vec::new();
            if let (Some(old), Some(new)) = (old, new) {
                field_changes(Some(&old.rules), Some(&new.rules), "", &mut changes);
            }

            Some(StepDiff {
                job: key.0.clone(),
                step: key.1.clone(),
                change,
                needs_added: new_needs.difference(&old_needs).cloned().collect(),
                needs_removed: old_needs.difference(&new_needs).cloned().collect(),
                changes,
            })
        })
        .collect()
}

fn secrets_diff(before: &[Secret], after: &[Secret]) -> Vec<SecretDiff> {
    type Key = (String, String, String, String, String);
    let index = |secrets: &[Secret]| -> BTreeMap<VaultKey, BTreeMap<Key, Used>> {
        secrets
            .iter()
            .map(|secret| {
                let usages = secret
                    .usages
                    .iter()
                    .map(|used| {
                        let key = (
                            used.project.clone(),
                            used.job.clone(),
                            used.step.clone(),
                            used.usage.program.clone(),
                            used.usage.source.identity().to_string(),
                        );

                        (key, used.clone())
                    })
                    .collect();

                (VaultKey::new(&secret.vault, &secret.key), usages)
            })
            .collect()
    };

    let (before, after) = (index(before), index(after));
    let empty = BTreeMap::new();
    let keys: BTreeSet<&VaultKey> = before.keys().chain(after.keys()).collect();
    keys.into_iter()
        .filter_map(|secret| {
            let (old, new) = (
                before.get(secret).unwrap_or(&empty),
                after.get(secret).unwrap_or(&empty),
            );
            let places: BTreeSet<&Key> = old.keys().chain(new.keys()).collect();
            let usages: Vec<UsageDiff> = places
                .into_iter()
                .filter_map(|place| match (old.get(place), new.get(place)) {
                    (None, Some(used)) => Some((UsageChange::Added, used)),
                    (Some(used), None) => Some((UsageChange::Removed, used)),
                    (Some(was), Some(used)) if was.usage.hash != used.usage.hash => {
                        Some((UsageChange::Changed, used))
                    }
                    _ => None,
                })
                .map(|(change, used)| UsageDiff {
                    change,
                    used: used.clone(),
                })
                .collect();

            (!usages.is_empty()).then(|| SecretDiff {
                vault: secret.vault.clone(),
                key: secret.key.clone(),
                usages,
            })
        })
        .collect()
}

/// A value of the rules the way an author writes it in nix, on one line, with brawl's own values
/// such as references and secrets shown by what they are.
pub(crate) fn written(value: &Value) -> String {
    let quote = |text: &str| {
        serde_json::to_string(text)
            .unwrap_or_default()
            .replace("${", "\\${")
    };
    let call = |name: &str, args: &[String]| format!("{name}({})", args.join(", "));
    let Value::Object(fields) = value else {
        return match value {
            Value::String(text) => quote(text),
            Value::Array(items) => {
                let items: Vec<String> = items.iter().map(written).collect();
                format!("[ {} ]", items.join(" "))
            }
            other => other.to_string(),
        };
    };

    let set = |fields: &Map<String, Value>| {
        let fields: Vec<String> = fields
            .iter()
            .map(|(name, value)| format!("{} = {};", brawl_rules::attribute(name), written(value)))
            .collect();

        format!("{{ {} }}", fields.join(" "))
    };
    let special = match fields.iter().next() {
        Some((name, inner)) if fields.len() == 1 && name.starts_with('$') => (&name[1..], inner),
        _ => return set(fields),
    };

    match special {
        ("ref", Value::Array(path)) => path
            .iter()
            .map(|name| brawl_rules::attribute(name.as_str().unwrap_or_default()))
            .collect::<Vec<_>>()
            .join("."),
        ("concat", Value::Array(parts)) => {
            let text: String = parts
                .iter()
                .map(|part| match part {
                    Value::String(text) => quote(text).trim_matches('"').to_owned(),
                    other => format!("${{{}}}", written(other)),
                })
                .collect();
            format!("\"{text}\"")
        }
        ("text", inner) => written(&inner["text"]),
        ("build", inner) => written(&inner["drv"]),
        ("data", inner) => call("data", &[written(inner)]),
        ("secret", inner) => {
            let vault = match inner["vault"]["kind"].as_str() {
                Some("custom") => inner["vault"]["name"].as_str().unwrap_or_default(),
                kind => kind.unwrap_or_default(),
            };
            let mut shown = format!(
                "secret {vault}/{}",
                inner["key"].as_str().unwrap_or_default()
            );
            if let Some(part) = inner["part"].as_str() {
                let _ = write!(shown, ".{part}");
            }

            if let Some(scope) = inner["scope"].as_object().filter(|scope| !scope.is_empty()) {
                let _ = write!(shown, " {}", set(scope));
            }

            shown
        }
        (name, Value::Array(args)) => call(name, &args.iter().map(written).collect::<Vec<_>>()),
        (name, Value::Object(args)) => call(name, &[set(args)]),
        (name, arg) => call(name, &[written(arg)]),
    }
}

/// The diff as a person reads it: each changed part, and under a step every field that changed.
pub fn show_diff(diff: &Diff) -> String {
    let short = |value: &Option<Value>| value.as_ref().map(written);
    let fields = |out: &mut String, changes: &[FieldChange]| {
        for change in changes {
            let _ = writeln!(out, "    {}", change.path);
            if let Some(before) = short(&change.before) {
                let _ = writeln!(out, "      - {before}");
            }

            if let Some(after) = short(&change.after) {
                let _ = writeln!(out, "      + {after}");
            }
        }
    };
    let usages = |out: &mut String, secrets: &[SecretDiff], indent: &str| {
        for secret in secrets {
            let _ = writeln!(
                out,
                "{indent}secret {}",
                vault_label(&secret.vault, &secret.key)
            );
            for usage in &secret.usages {
                let used = &usage.used;
                let _ = writeln!(
                    out,
                    "{indent}  {}: {} {}.{}{}",
                    label(usage.change),
                    used.project,
                    used.job,
                    used.step,
                    used.usage.program,
                );
            }
        }
    };

    let mut out = String::new();
    for (name, project) in &diff.projects {
        match project.change {
            Some(change) => {
                let _ = writeln!(out, "project {name} ({})", change_label(change));
            }
            None => {
                let _ = writeln!(out, "project {name}");
            }
        }

        fields(&mut out, &project.changes);
        for job in &project.jobs {
            let _ = writeln!(out, "  job {} ({})", job.job, change_label(job.change));
            fields(&mut out, &job.changes);
        }

        for step in &project.steps {
            let _ = writeln!(
                out,
                "  step {}.{} ({})",
                step.job,
                step.step,
                change_label(step.change)
            );
            for needed in &step.needs_added {
                let _ = writeln!(out, "    needs + {needed}");
            }

            for needed in &step.needs_removed {
                let _ = writeln!(out, "    needs - {needed}");
            }

            fields(&mut out, &step.changes);
        }

        usages(&mut out, &project.secrets, "  ");
    }

    usages(&mut out, &diff.secrets, "");

    out
}

fn change_label(change: Change) -> &'static str {
    match change {
        Change::Added => "added",
        Change::Removed => "removed",
        Change::Changed => "changed",
    }
}

fn label(change: UsageChange) -> &'static str {
    match change {
        UsageChange::Added => "added",
        UsageChange::Removed => "removed",
        UsageChange::Changed => "changed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_values_as_written() {
        let cases = [
            (json!("a ${b}"), r#""a \${b}""#),
            (json!([1, true]), "[ 1 true ]"),
            (
                json!({ "$ref": ["steps", "my-step", "out"] }),
                "steps.my-step.out",
            ),
            (
                json!({ "$concat": ["#", json!({ "$ref": ["event", "number"] }), "!"] }),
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
                json!({ "$eq": [json!({ "$ref": ["event", "state"] }), "open"] }),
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
}
