//! The step graph `brawl plan` prints: every step of every job with what it needs, the hashes it is
//! compared by, and every place a secret reaches a program.
//!
//! A step's `definition` is a hash of everything about it, its builds included, and is what a step
//! is reused by. A usage of a secret has a hash of the program it reaches, which is what an
//! approval is kept under.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::expr::{Access, Permission, SecretPart};
use crate::plan::Vault;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Graph {
    pub version: u32,
    pub systems: Vec<String>,
    /// The secrets of the repository's vault and of custom vaults that a step uses.
    pub secrets: Vec<Secret>,
    pub projects: BTreeMap<String, Project>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// The secrets of the project's own vault that a step uses.
    pub secrets: Vec<Secret>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<Value>,
    pub jobs: BTreeMap<String, Job>,
}

/// A secret, and every program it reaches.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Secret {
    pub vault: Vault,
    pub key: String,
    pub kind: String,
    pub usages: Vec<Used>,
}

/// A usage, with where it is.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Used {
    pub project: String,
    pub job: String,
    pub step: String,
    #[serde(flatten)]
    pub usage: Usage,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub on: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock: Option<String>,
    pub require: Value,
    pub bypass: Value,
    pub steps: BTreeMap<String, Node>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub kind: String,
    /// The steps of the job this one reads, and so runs after.
    pub needs: BTreeSet<String>,
    pub definition: String,
    /// The step as the rules have it, with every reference left for the runner.
    pub rules: Value,
    pub usages: Vec<Usage>,
}

/// A secret that reaches a program of a step.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// The JSON pointer of the program inside its step, which is empty for a `step` itself.
    pub program: String,
    pub source: UsageSource,
    pub hash: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UsageSource {
    Vault {
        vault: Vault,
        key: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        scope: BTreeMap<Permission, Access>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<SecretPart>,
    },
    /// A secret output of a step of the same job. The step is empty for a resource reading its
    /// own as `prev`. `from` is every secret that went into the step that wrote it.
    Output {
        step: String,
        field: String,
        from: Vec<VaultKey>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultKey {
    pub vault: Vault,
    pub key: String,
}

impl VaultKey {
    pub fn new(vault: &Vault, key: &str) -> Self {
        VaultKey {
            vault: vault.clone(),
            key: key.to_owned(),
        }
    }
}

impl UsageSource {
    /// What tells this source from others. A new scope or `from` is a change of the same source,
    /// which the usage's hash tells.
    // shortcut: one program given one secret twice under different scopes is counted once, split
    // the key by occurrence if that is ever written.
    pub fn identity(&self) -> Value {
        match self {
            UsageSource::Output { step, field, .. } => json!({ "step": step, "field": field }),
            UsageSource::Vault {
                vault, key, part, ..
            } => json!({ "vault": vault, "key": key, "part": part }),
        }
    }

    /// Everything an approval of this source covers, which `from` is not part of since the
    /// steps it names are approved on their own.
    pub(crate) fn fingerprint(&self) -> Value {
        match self {
            UsageSource::Output { step, field, .. } => json!({ "step": step, "field": field }),
            vault => serde_json::to_value(vault).unwrap_or_default(),
        }
    }
}

/// `value` with every part `replace` gives a value for replaced by it.
pub(crate) fn map(value: &Value, replace: &dyn Fn(&Value) -> Option<Value>) -> Value {
    if let Some(replaced) = replace(value) {
        return replaced;
    }

    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(name, field)| (name.clone(), map(field, replace)))
                .collect::<Map<_, _>>(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|item| map(item, replace)).collect()),
        other => other.clone(),
    }
}
