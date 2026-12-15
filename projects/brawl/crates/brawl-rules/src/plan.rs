//! The plan of a repository. These types are the whole format, and
//! their JSON Schema is what the nix library is made from.
//!
//! A plan holds steps and nothing that calls them. A function an author
//! reuses has already run by the time the plan is written.

use std::borrow::Cow;
use std::collections::BTreeMap;

use schemars::generate::SchemaSettings;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::Error;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::builtin::{
    ApprovalOutputs, ChangedOutputs, CoverageOutputs, EachOutputs, PlainEvent, PullRequestEvent,
    PushEvent, Reads, TagEvent,
};
use crate::expr::Expr;
use crate::function::{
    Followed, Function, GateArgs, Given, Inner, Item, JobArgs, Kit, PerSystem, Prev,
};
use crate::types::Type;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-scope" = "plan"))]
pub struct Plan {
    #[schemars(extend("const" = 3))]
    pub version: u32,
    /// Every system a step of the plan can run on.
    #[schemars(extend("x-nix" = "systems"))]
    pub systems: Vec<String>,
    /// The rules of each project, by the name the panel shows for it. A
    /// repository can have several, and one named `default` is shown under
    /// the name of the repository.
    #[schemars(extend("x-nix" = "projects"))]
    pub projects: BTreeMap<String, Function<Kit, Project>>,
    /// The place each part was written at, by the JSON pointer of the part.
    #[serde(default)]
    #[schemars(extend("x-nix" = "sources"))]
    pub sources: BTreeMap<String, Place>,
    /// The text of each file a place is in, by its name within the flake.
    #[serde(default)]
    #[schemars(extend("x-nix" = "files"))]
    pub files: BTreeMap<String, String>,
}

/// Where nix says an attribute was written: the column its name starts at.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// The file within the flake.
    pub file: String,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-scope" = "project"))]
pub struct Project {
    #[serde(default)]
    pub secrets: BTreeMap<String, Secret>,
    #[serde(default)]
    pub jobs: BTreeMap<String, Job>,
    pub coverage: Option<Coverage>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Coverage {
    /// The lcov report of each check, by a name for it. A check that has
    /// several, such as one for each system, gives a list.
    pub reports: BTreeMap<String, Expr>,
}

/// A secret of a vault, by the key the vault has it under. Its value and
/// everything else about it are set in the panel. The name a project gives
/// it is its own, and only the jobs of that project can use it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Secret {
    /// A value that is handed over as it is.
    Raw {
        #[serde(default)]
        vault: Vault,
        key: String,
    },
    /// A GitHub App, which gives out a token of one scope at a time.
    GithubApp {
        #[serde(default)]
        vault: Vault,
        key: String,
    },
    /// An AWS role. brawl takes it on for each step, and `env` has the
    /// short-lived credentials.
    AwsRole {
        #[serde(default)]
        vault: Vault,
        key: String,
    },
}

impl Secret {
    pub fn vault(&self) -> &Vault {
        match self {
            Secret::Raw { vault, .. }
            | Secret::GithubApp { vault, .. }
            | Secret::AwsRole { vault, .. } => vault,
        }
    }

    /// The kind, as the plan writes it.
    pub fn kind(&self) -> &'static str {
        match self {
            Secret::Raw { .. } => "raw",
            Secret::GithubApp { .. } => "githubApp",
            Secret::AwsRole { .. } => "awsRole",
        }
    }

    pub fn key(&self) -> &str {
        match self {
            Secret::Raw { key, .. }
            | Secret::GithubApp { key, .. }
            | Secret::AwsRole { key, .. } => key,
        }
    }
}

/// Where a secret is kept, which also says who approves the code it is
/// handed to.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Vault {
    /// The vault each project has of its own.
    #[default]
    Project,
    /// The vault every project of the repository shares.
    Repo,
    /// A vault made in the panel, which grants the repositories and projects
    /// that can use it.
    #[schemars(extend("x-params" = ["name"]))]
    Custom { name: String },
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-scope" = "job"))]
pub struct Job {
    pub on: Triggers,
    /// A group shared across jobs. Two jobs with the same lock never run at
    /// the same time.
    pub lock: Option<String>,
    pub steps: Function<JobArgs, Steps>,
    /// The merge of the pull request is held until all of these hold.
    #[serde(default)]
    pub require: Function<GateArgs, Vec<Expr>>,
    /// Who can merge the pull request anyway.
    #[serde(default)]
    pub bypass: Vec<String>,
}

/// What starts a job. A job has exactly one, and `event` has its fields.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Triggers {
    #[schemars(extend("x-view" = "flat"))]
    pub pull_request: Option<PullRequestTrigger>,
    #[schemars(extend("x-view" = "flat"))]
    pub push: Option<PushTrigger>,
    #[schemars(extend("x-view" = "flat"))]
    pub tag: Option<TagTrigger>,
    #[schemars(extend("x-view" = "flat"))]
    pub schedule: Option<Schedule>,
    #[schemars(extend("x-view" = "flat"))]
    pub dispatch: Option<Dispatch>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-fields" = fields::<PullRequestEvent>()))]
pub struct PullRequestTrigger {
    /// Regular expressions, one of which the whole name of the target
    /// branch has to match. Every target starts the job without any.
    #[serde(default)]
    pub into: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-fields" = fields::<PushEvent>()))]
pub struct PushTrigger {
    #[serde(default)]
    pub branches: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-fields" = fields::<TagEvent>()))]
pub struct TagTrigger {
    #[serde(default)]
    pub names: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-fields" = fields::<PlainEvent>()))]
pub struct Schedule {
    pub cron: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-fields" = fields::<PlainEvent>()))]
pub struct Dispatch {
    /// What a person fills in to start the job. `event` has each by name.
    #[serde(default)]
    #[schemars(extend("x-view" = "flat"))]
    pub fields: BTreeMap<String, DispatchField>,
}

/// A field of a dispatch: a type alone, or a type with what the panel
/// shows for it.
#[derive(Debug, JsonSchema)]
#[serde(untagged)]
pub enum DispatchField {
    Bare(Type),
    Shown(Shown),
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shown {
    #[schemars(extend("x-view" = "flat"))]
    pub r#type: Type,
    pub default: Option<Expr>,
    /// A regular expression the whole text has to match.
    pub pattern: Option<String>,
    pub help: Option<String>,
    pub placeholder: Option<String>,
}

// The derived reader of an untagged enum only says that nothing matched. A
// bare type has text under `type`, so the two are told apart by that and
// each is read with its own errors.
impl<'de> Deserialize<'de> for DispatchField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if value["type"].is_string() {
            Type::deserialize(value)
                .map(DispatchField::Bare)
                .map_err(D::Error::custom)
        } else {
            Shown::deserialize(value)
                .map(DispatchField::Shown)
                .map_err(D::Error::custom)
        }
    }
}

impl DispatchField {
    pub fn r#type(&self) -> &Type {
        match self {
            DispatchField::Bare(ty) => ty,
            DispatchField::Shown(shown) => &shown.r#type,
        }
    }
}

/// The schema of the fields a part has for a reference to it that no rule
/// declares.
fn fields<T: JsonSchema>() -> Value {
    let mut settings = SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    settings.meta_schema = None;

    settings
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value()
}

/// Steps by name. A function that returns several is written as a group,
/// and each of its steps is named `<group>.<step>`.
#[derive(Debug, Default, Deserialize)]
#[serde(transparent)]
pub struct Steps(pub BTreeMap<String, Node>);

impl JsonSchema for Steps {
    fn schema_name() -> Cow<'static, str> {
        "Steps".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "object",
            "additionalProperties": generator.subschema_for::<Node>(),
            "x-groups": ".",
        })
    }
}

/// One step of a job. A step reads the outputs of another through
/// `steps`, and runs once every step it reads has succeeded.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[schemars(extend("x-fields" = fields::<Reads>()))]
pub enum Node {
    Step(Box<Step>),
    Resource(Box<Resource>),
    Together(Box<Together>),
    Changed(Changed),
    Coverage(CoverageStep),
    Approval(Approval),
    Each(Each),
    Follow(Follow),
}

/// Runs one program in a sandbox.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-systems" = "systems"))]
pub struct Step {
    /// The systems the step runs on, which are those of the plan when it
    /// is left out.
    pub systems: Option<Vec<String>>,
    /// The program, for each system the step runs on. It is built for the
    /// machine the step runs on.
    pub run: PerSystem<Expr>,
    pub args: Option<Expr>,
    pub env: Option<Expr>,
    pub network: Option<bool>,
    /// What the program writes as JSON to the file `$BRAWL_OUTPUT` names.
    #[serde(default)]
    #[schemars(extend("x-view" = "flat"))]
    pub out: BTreeMap<String, Type>,
    /// The same for `$BRAWL_SECRET_OUTPUT`. These are never shown.
    #[serde(default)]
    #[schemars(extend("x-view" = "flat"))]
    pub secret_out: BTreeMap<String, Type>,
    // `if` is a word of nix, so a field cannot be called that.
    #[schemars(extend("x-reserved" = true))]
    pub when: Option<Expr>,
    /// Runs the step even when nothing it reads has changed.
    #[schemars(extend("x-reserved" = true))]
    pub rerun: Option<bool>,
    /// Lets a newer event of the same key stop the step while it runs.
    #[schemars(extend("x-reserved" = true))]
    pub cancellable: Option<bool>,
}

/// A program a `resource` runs on the machine its step got.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Command {
    /// The program, for each system the step runs on.
    pub run: PerSystem<Expr>,
    pub args: Option<Expr>,
    pub env: Option<Expr>,
    pub network: Option<bool>,
    /// The command runs only while this holds.
    pub when: Option<Expr>,
}

/// One program of a `together`, which runs after the ones written before
/// it, in the folder they share.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TogetherCommand {
    /// The name the commands after it read it under, as `self.<id>`.
    pub id: Option<String>,
    /// The program, for each system the step runs on.
    pub run: PerSystem<Expr>,
    pub args: Option<Expr>,
    pub env: Option<Expr>,
    pub network: Option<bool>,
    /// The command runs only while this holds. A command that is skipped
    /// skips every command that reads it.
    pub when: Option<Expr>,
    /// Runs the command even when one before it failed, as long as every
    /// command it reads succeeded.
    pub always: Option<bool>,
    /// What the program writes as JSON to the file `$BRAWL_OUTPUT` names.
    #[serde(default)]
    #[schemars(extend("x-view" = "flat"))]
    pub out: BTreeMap<String, Type>,
    /// The same for `$BRAWL_SECRET_OUTPUT`. These are never shown.
    #[serde(default)]
    #[schemars(extend("x-view" = "flat"))]
    pub secret_out: BTreeMap<String, Type>,
}

/// Something that outlives the run that made it, such as a comment on a
/// pull request. `create` and `update` write its outputs, which brawl keeps
/// under the name of the step and hands to `update` and `destroy` as
/// `prev`.
///
/// With `update`, every change calls it, and it can replace the resource
/// and write outputs that are new. Without, every change is `destroy` and
/// then `create`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-scope" = "resource", "x-systems" = "systems"))]
pub struct Resource {
    /// The systems the resource is applied on, which are those of the plan
    /// when it is left out.
    pub systems: Option<Vec<String>>,
    /// The resource is destroyed once this is false.
    #[schemars(extend("x-reserved" = true))]
    pub when: Option<Expr>,
    /// How long the resource lasts after it was last applied.
    pub ttl: Option<String>,
    /// What `create` and `update` write as JSON to the file `$BRAWL_OUTPUT`
    /// names.
    #[serde(default)]
    #[schemars(extend("x-view" = "flat"))]
    pub out: BTreeMap<String, Type>,
    /// The same for `$BRAWL_SECRET_OUTPUT`. These are never shown.
    #[serde(default)]
    #[schemars(extend("x-view" = "flat"))]
    pub secret_out: BTreeMap<String, Type>,
    pub create: Command,
    pub update: Option<Given<Prev, Command>>,
    pub destroy: Option<Given<Prev, Command>>,
    #[schemars(extend("x-reserved" = true))]
    pub rerun: Option<bool>,
    #[schemars(extend("x-reserved" = true))]
    pub cancellable: Option<bool>,
}

/// Commands that run in order on one machine, in a folder they share.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-scope" = "together", "x-systems" = "systems"))]
pub struct Together {
    /// The systems the commands run on, which are those of the plan when it
    /// is left out.
    pub systems: Option<Vec<String>>,
    #[schemars(extend("x-named" = "id"))]
    pub commands: Given<Inner, Vec<TogetherCommand>>,
    /// What the steps outside read, so that they do not depend on the ids
    /// of the commands.
    #[serde(default)]
    #[schemars(extend("x-view" = "flat"))]
    pub out: Given<Inner, BTreeMap<String, Expr>>,
    #[schemars(extend("x-reserved" = true))]
    pub when: Option<Expr>,
    #[schemars(extend("x-reserved" = true))]
    pub rerun: Option<bool>,
    #[schemars(extend("x-reserved" = true))]
    pub cancellable: Option<bool>,
}

/// True if a build differs from the same build at another commit.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-fields" = fields::<ChangedOutputs>()))]
pub struct Changed {
    /// The commit to compare with.
    pub since: Expr,
    pub of: Expr,
    #[schemars(extend("x-reserved" = true))]
    pub when: Option<Expr>,
}

/// Compares the coverage of the commit with that of another.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-fields" = fields::<CoverageOutputs>()))]
pub struct CoverageStep {
    pub against: Expr,
    #[schemars(extend("x-reserved" = true))]
    pub when: Option<Expr>,
}

/// Waits for a person to approve in the panel. One that is rejected, or
/// that nobody answers before `timeout`, has failed.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-fields" = fields::<ApprovalOutputs>()))]
pub struct Approval {
    #[serde(default)]
    pub from: Vec<String>,
    pub message: Option<Expr>,
    pub timeout: Option<String>,
    #[schemars(extend("x-reserved" = true))]
    pub when: Option<Expr>,
}

/// A step for each element of a list.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend(
    "x-scope" = "each",
    "x-params" = ["over", "body"],
    "x-fields" = fields::<EachOutputs>(),
))]
pub struct Each {
    pub over: Expr,
    pub body: Given<Item, EachBody>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EachBody {
    /// The name of the element, which tells its step from the others.
    pub key: Expr,
    /// The keys of the elements this one waits for.
    pub after: Option<Expr>,
    pub r#do: Box<Node>,
}

/// A resource that is worked out again for each state another step passes
/// through, and reconciled: created the first time, then updated or
/// replaced when what it works out to differs from what was last applied.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(extend("x-scope" = "follow", "x-params" = ["of", "resource"]))]
pub struct Follow {
    /// The step that is followed, or several by name.
    pub of: Expr,
    #[schemars(extend("x-view" = "flat"))]
    pub resource: Given<Followed, Box<Node>>,
}
