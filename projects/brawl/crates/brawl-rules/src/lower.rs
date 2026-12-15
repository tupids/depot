//! Lowering checked rules into the step graph `brawl plan` prints.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::check::{Cx, Source};
use crate::graph::*;
use crate::plan::{Plan, Vault};

pub(crate) fn lower(rules: &Value, plan: &Plan, cx: &Cx) -> Graph {
    let mut root: BTreeMap<VaultKey, Secret> = BTreeMap::new();
    let mut projects = BTreeMap::new();
    for (name, written) in &plan.projects {
        let at = child("/projects", name);
        let declared = &written.0.secrets;
        let project_rules = by_vault(&rules.pointer(&at).cloned().unwrap_or_default(), declared);
        let kinds: BTreeMap<VaultKey, String> = declared
            .values()
            .map(|secret| {
                (
                    VaultKey::new(secret.vault(), secret.key()),
                    secret.kind().to_owned(),
                )
            })
            .collect();

        let mut own: BTreeMap<VaultKey, Secret> = BTreeMap::new();
        let mut jobs = BTreeMap::new();
        for job_name in written.0.jobs.keys() {
            let job_at = child(&child(&at, "jobs"), job_name);
            let job_rules = rules.pointer(&job_at).unwrap_or(&Value::Null);
            let steps_at = child(&job_at, "steps");
            let names: Vec<String> = job_rules["steps"]
                .as_object()
                .map(|steps| steps.keys().cloned().collect())
                .unwrap_or_default();

            let mut sources: BTreeMap<String, Vec<(String, Source)>> = BTreeMap::new();
            for used in &cx.uses {
                let Some(step) = names.iter().find(|step| {
                    let step_at = child(&steps_at, step);
                    used.at == step_at || used.at.starts_with(&format!("{step_at}/"))
                }) else {
                    continue;
                };

                sources
                    .entry(step.clone())
                    .or_default()
                    .push((used.at.clone(), used.source.clone()));
            }

            let vaults = Vaults {
                declared,
                sources: &sources,
            };
            let mut steps = BTreeMap::new();
            for step in &names {
                let step_at = child(&steps_at, step);
                let node_rules = by_vault(
                    &rules.pointer(&step_at).cloned().unwrap_or_default(),
                    declared,
                );
                let mut usages: BTreeMap<(String, String), Usage> = BTreeMap::new();
                for (at, source) in sources.get(step).into_iter().flatten() {
                    let Some(program) = program_of(rules, &step_at, at) else {
                        continue;
                    };

                    let Some(source) = vaults.resolve(step, source) else {
                        continue;
                    };

                    let program_rules = node_rules.pointer(&program);
                    let hash = usage_hash(&source, program_rules.unwrap_or(&Value::Null));
                    let identity = source.identity().to_string();
                    usages.insert(
                        (program.clone(), identity),
                        Usage {
                            program,
                            source,
                            hash,
                        },
                    );
                }

                let usages: Vec<Usage> = usages.into_values().collect();
                for usage in &usages {
                    let keys = match &usage.source {
                        UsageSource::Vault { vault, key, .. } => vec![VaultKey::new(vault, key)],
                        UsageSource::Output { from, .. } => from.clone(),
                    };

                    for key in keys {
                        let listed = if key.vault == Vault::Project {
                            &mut own
                        } else {
                            &mut root
                        };
                        let kind = kinds.get(&key).cloned().unwrap_or_default();
                        let entry = listed.entry(key.clone()).or_insert_with(|| Secret {
                            vault: key.vault.clone(),
                            key: key.key.clone(),
                            kind,
                            usages: Vec::new(),
                        });
                        if entry.kind.is_empty() {
                            entry.kind = kinds.get(&key).cloned().unwrap_or_default();
                        }

                        entry.usages.push(Used {
                            project: name.clone(),
                            job: job_name.clone(),
                            step: step.clone(),
                            usage: usage.clone(),
                        });
                    }
                }

                steps.insert(
                    step.clone(),
                    Node {
                        kind: node_rules["kind"].as_str().unwrap_or_default().to_owned(),
                        needs: cx.needs.get(&step_at).cloned().unwrap_or_default(),
                        definition: digest(&node_rules),
                        rules: node_rules,
                        usages,
                    },
                );
            }

            jobs.insert(
                job_name.clone(),
                Job {
                    on: job_rules["on"].clone(),
                    lock: job_rules["lock"].as_str().map(str::to_owned),
                    require: job_rules.get("require").cloned().unwrap_or(json!([])),
                    bypass: job_rules.get("bypass").cloned().unwrap_or(json!([])),
                    steps,
                },
            );
        }

        projects.insert(
            name.clone(),
            Project {
                secrets: own.into_values().collect(),
                coverage: project_rules.get("coverage").cloned(),
                jobs,
            },
        );
    }

    Graph {
        version: 1,
        systems: plan.systems.clone(),
        secrets: root.into_values().collect(),
        projects,
    }
}

/// The secrets of one job, for working out where a secret output came from.
struct Vaults<'a> {
    declared: &'a BTreeMap<String, crate::plan::Secret>,
    /// Every secret put into each step, by where it was put.
    sources: &'a BTreeMap<String, Vec<(String, Source)>>,
}

impl Vaults<'_> {
    fn resolve(&self, step: &str, source: &Source) -> Option<UsageSource> {
        match source {
            Source::Declared { name, scope, part } => {
                let secret = self.declared.get(name)?;

                Some(UsageSource::Vault {
                    vault: secret.vault().clone(),
                    key: secret.key().to_owned(),
                    scope: scope.clone(),
                    part: *part,
                })
            }
            Source::Output {
                binder,
                step: written,
                field,
            } => {
                // `self` and `prev` read the step the usage is in.
                let (shown, from) = if binder == "steps" {
                    (written.clone(), written.as_str())
                } else {
                    (String::new(), step)
                };

                Some(UsageSource::Output {
                    step: shown,
                    field: field.clone(),
                    from: self.of(from, &mut BTreeSet::new()).into_iter().collect(),
                })
            }
        }
    }

    /// Every secret of a vault that went into `step`, through the steps it reads too.
    fn of(&self, step: &str, seen: &mut BTreeSet<String>) -> BTreeSet<VaultKey> {
        let mut found = BTreeSet::new();
        if !seen.insert(step.to_owned()) {
            return found;
        }

        for (_, source) in self.sources.get(step).into_iter().flatten() {
            match source {
                Source::Declared { name, .. } => {
                    if let Some(secret) = self.declared.get(name) {
                        found.insert(VaultKey::new(secret.vault(), secret.key()));
                    }
                }
                Source::Output {
                    binder, step: read, ..
                } if binder == "steps" => found.extend(self.of(read, seen)),
                Source::Output { .. } => {}
            }
        }

        found
    }
}

/// The pointer inside the step at `step_at` of the program that holds `at`: the nearest object
/// around it with a `run`.
fn program_of(rules: &Value, step_at: &str, at: &str) -> Option<String> {
    let mut place = at;
    loop {
        if rules
            .pointer(place)
            .is_some_and(|value| value.get("run").is_some())
        {
            return Some(place[step_at.len()..].to_owned());
        }

        if place.len() <= step_at.len() {
            return None;
        }

        place = &place[..place.rfind('/')?];
    }
}

/// The hash of a usage: the secret and everything about the program that runs. A build under
/// `data` is never executed, so a new one leaves it as it is.
fn usage_hash(source: &UsageSource, program: &Value) -> String {
    digest(&json!({
        "source": source.fingerprint(),
        "run": program.get("run"),
        "args": program.get("args").map(without_data),
        "env": program.get("env").map(without_data),
        "network": program.get("network"),
    }))
}

fn child(at: &str, name: &str) -> String {
    format!("{at}/{}", name.replace('~', "~0").replace('/', "~1"))
}

fn without_data(value: &Value) -> Value {
    map(value, &|value| match value {
        Value::Object(fields) if fields.contains_key("$data") => Some(json!({ "$data": null })),
        _ => None,
    })
}

// The name a project gives a secret is its own, so a secret is named by its vault and key.
fn by_vault(value: &Value, declared: &BTreeMap<String, crate::plan::Secret>) -> Value {
    map(value, &|value| {
        let handle = value.get("$secret")?.as_object()?;
        let secret = declared.get(handle.get("name")?.as_str()?)?;
        let mut handle = handle.clone();
        handle.remove("name");
        handle.insert("vault".to_owned(), json!(secret.vault()));
        handle.insert("key".to_owned(), json!(secret.key()));

        Some(json!({ "$secret": handle }))
    })
}

// serde_json keeps the fields of an object sorted, so the same value always prints the same.
fn digest(value: &Value) -> String {
    let digest = Sha256::digest(value.to_string());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();

    format!("sha256:{hex}")
}
