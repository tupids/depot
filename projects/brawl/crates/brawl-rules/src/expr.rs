//! The values of a rule.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::types::Type;

/// A value as it was written, or one that is only known once a job runs.
#[derive(Clone, Debug, PartialEq, JsonSchema)]
#[serde(untagged)]
pub enum Expr {
    Special(Special),
    Null,
    Bool(bool),
    Int(i64),
    Number(f64),
    String(String),
    List(Vec<Expr>),
    // A name that starts with `$` is one of brawl's values, as the reader below takes it.
    #[schemars(extend("propertyNames" = { "not": { "pattern": "^\\$" } }))]
    Map(BTreeMap<String, Expr>),
}

// The derived reader would take a `$ref` that is written wrong for an
// attribute set an author wrote. A set with a name that starts with `$` is
// always one of brawl's own values, so it is read as one or refused.
impl<'de> Deserialize<'de> for Expr {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let read = |value: Value| Expr::deserialize(value).map_err(D::Error::custom);

        Ok(match Value::deserialize(deserializer)? {
            Value::Null => Expr::Null,
            Value::Bool(bool) => Expr::Bool(bool),
            Value::Number(number) => match number.as_i64() {
                Some(whole) => Expr::Int(whole),
                None => Expr::Number(
                    number
                        .as_f64()
                        .ok_or_else(|| D::Error::custom(format!("{number} is not a number")))?,
                ),
            },
            Value::String(string) => Expr::String(string),
            Value::Array(items) => {
                Expr::List(items.into_iter().map(read).collect::<Result<_, _>>()?)
            }
            Value::Object(fields) if fields.keys().any(|name| name.starts_with('$')) => {
                Expr::Special(
                    Special::deserialize(Value::Object(fields)).map_err(D::Error::custom)?,
                )
            }
            Value::Object(fields) => Expr::Map(
                fields
                    .into_iter()
                    .map(|(name, value)| Ok((name, read(value)?)))
                    .collect::<Result<_, D::Error>>()?,
            ),
        })
    }
}

/// A value brawl gives a meaning to. The plan holds it under one key that
/// starts with `$`, which no attribute set an author writes has.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub enum Special {
    /// The value at this path. The first name is an argument of the
    /// function the reference is in, such as `event`, `steps` or `prev`.
    /// A `match` and a `map` add a name of their own, for the arm or the
    /// element they hand over.
    #[serde(rename = "$ref")]
    #[schemars(extend("x-nix" = "reference"))]
    Ref(Vec<String>),
    /// Text made of these parts, in order.
    #[serde(rename = "$concat")]
    #[schemars(extend("x-nix" = "interpolation"))]
    Concat(Vec<Expr>),
    /// Text that names store paths, and what is built for them to exist.
    #[serde(rename = "$text")]
    #[schemars(extend("x-nix" = "text"))]
    Text {
        #[schemars(extend("x-nix" = "text"))]
        text: Box<Expr>,
        #[schemars(extend("x-nix" = "context"))]
        builds: Vec<String>,
    },

    #[serde(rename = "$build")]
    #[schemars(extend("x-nix" = "derivation"))]
    Build {
        #[schemars(extend("x-nix" = "drvPath"))]
        drv: String,
        #[schemars(extend("x-nix" = "name"))]
        name: String,
        #[schemars(extend("x-nix" = "system"))]
        system: String,
    },

    /// A function in a place where brawl hands a function nothing, by the
    /// names of its arguments. No plan that has one is right.
    #[serde(rename = "$function")]
    #[schemars(extend("x-nix" = "function"))]
    Function(Vec<String>),
    /// A build that is carried as content and never executed, so a new
    /// build of it asks for no new approval.
    #[serde(rename = "$data")]
    #[schemars(extend("x-fn" = "data"))]
    Data(Box<Expr>),
    /// A secret a project declares. `scope` is what a token of it may do,
    /// and `part` reads one thing a secret of its kind gives.
    #[serde(rename = "$secret")]
    #[schemars(extend("x-each" = {
        "in": [["project", "secrets"]],
        "name": "name",
        "rest": "scope",
        "choose": "part",
    }))]
    Secret {
        name: String,
        #[serde(default)]
        scope: BTreeMap<Permission, Access>,
        part: Option<SecretPart>,
    },

    #[serde(rename = "$eq")]
    #[schemars(extend("x-fn" = "eq"))]
    Eq(Box<Expr>, Box<Expr>),
    #[serde(rename = "$gt")]
    #[schemars(extend("x-fn" = "gt"))]
    Gt(Box<Expr>, Box<Expr>),
    #[serde(rename = "$gte")]
    #[schemars(extend("x-fn" = "gte"))]
    Gte(Box<Expr>, Box<Expr>),
    #[serde(rename = "$lt")]
    #[schemars(extend("x-fn" = "lt"))]
    Lt(Box<Expr>, Box<Expr>),
    #[serde(rename = "$lte")]
    #[schemars(extend("x-fn" = "lte"))]
    Lte(Box<Expr>, Box<Expr>),
    /// True if the whole string matches the regular expression.
    #[serde(rename = "$matches")]
    #[schemars(extend("x-fn" = "matches"))]
    Matches(Box<Expr>, String),
    /// True if an enum holds this one of its values.
    #[serde(rename = "$is")]
    #[schemars(extend("x-fn" = "is", "x-choices" = true))]
    Is(Box<Expr>, String),
    #[serde(rename = "$not")]
    #[schemars(extend("x-fn" = "not"))]
    Not(Box<Expr>),
    #[serde(rename = "$any")]
    #[schemars(extend("x-fn" = "any"))]
    Any(Vec<Expr>),
    #[serde(rename = "$all")]
    #[schemars(extend("x-fn" = "all"))]
    All(Vec<Expr>),
    /// The second value if the first holds, and the third if it does not.
    /// `then` is a word of nix, so `cond.then a b` cannot be written.
    #[serde(rename = "$pick")]
    #[schemars(extend("x-fn" = "pick"))]
    Pick(Box<Expr>, Box<Expr>, Box<Expr>),
    #[serde(rename = "$contains")]
    #[schemars(extend("x-fn" = "contains"))]
    Contains(Box<Expr>, Box<Expr>),
    #[serde(rename = "$length")]
    #[schemars(extend("x-fn" = "length"))]
    Length(Box<Expr>),
    #[serde(rename = "$at")]
    #[schemars(extend("x-fn" = "at"))]
    At(Box<Expr>, Box<Expr>),
    #[serde(rename = "$parseNumber")]
    #[schemars(extend("x-fn" = "parseNumber"))]
    ParseNumber(Box<Expr>),
    #[serde(rename = "$parseBool")]
    #[schemars(extend("x-fn" = "parseBool"))]
    ParseBool(Box<Expr>),
    #[serde(rename = "$toJson")]
    #[schemars(extend("x-fn" = "toJson"))]
    ToJson(Box<Expr>),
    #[serde(rename = "$fromJson")]
    #[schemars(extend("x-fn" = "fromJson", "x-params" = ["type", "text"]))]
    FromJson {
        #[schemars(extend("x-view" = "flat"))]
        r#type: Type,
        text: Box<Expr>,
    },
    /// A value for each arm of a union. Each reads what its arm holds
    /// under the name `as` gives it. An arm that is left out gives
    /// nothing, so a match that does not cover every arm is optional.
    #[serde(rename = "$match")]
    #[schemars(extend("x-fn" = "match", "x-arms" = {"of": "of", "as": "as", "arms": "arms", "name": "arm"}))]
    Match {
        of: Box<Expr>,
        r#as: String,
        arms: BTreeMap<String, Expr>,
    },

    /// `to` for each element of the list. `to` reads the element under
    /// the name `as` gives it.
    #[serde(rename = "$map")]
    #[schemars(extend("x-fn" = "map", "x-items" = {"of": "of", "as": "as", "to": "to", "name": "element"}))]
    Map {
        of: Box<Expr>,
        r#as: String,
        to: Box<Expr>,
    },
    /// The elements of the list `to` holds for.
    #[serde(rename = "$filter")]
    #[schemars(extend("x-fn" = "filter", "x-items" = {"of": "of", "as": "as", "to": "to", "name": "element", "keeps": true}))]
    Filter {
        of: Box<Expr>,
        r#as: String,
        to: Box<Expr>,
    },
}

/// The repository permissions of a GitHub App, from
/// https://docs.github.com/en/rest/apps/apps#create-an-installation-access-token-for-an-app
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Actions,
    Administration,
    Checks,
    Codespaces,
    Contents,
    DependabotSecrets,
    Deployments,
    Environments,
    Issues,
    Metadata,
    Packages,
    Pages,
    PullRequests,
    RepositoryHooks,
    RepositoryProjects,
    SecretScanningAlerts,
    Secrets,
    SecurityEvents,
    SingleFile,
    Statuses,
    VulnerabilityAlerts,
    Workflows,
}

/// One thing a secret gives next to itself.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum SecretPart {
    /// The variables that hold the short-lived credentials of an AWS role.
    Env,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    Read,
    Write,
}
