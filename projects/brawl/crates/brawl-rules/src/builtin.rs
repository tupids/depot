//! The values brawl makes itself and hands to a rule.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestEvent {
    pub repo: String,
    /// The merge commit the job runs on.
    pub sha: String,
    pub number: u64,
    pub base: String,
    pub head: String,
    /// A pull request closing is an event of its job too.
    pub state: PullRequestState,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PullRequestState {
    Draft,
    Open,
    Closed,
    Merged,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushEvent {
    pub repo: String,
    pub sha: String,
    pub branch: String,
    /// The commit the branch was on before the push.
    pub before: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TagEvent {
    pub repo: String,
    pub sha: String,
    pub tag: String,
}

/// What a schedule and a dispatch hand a job. A dispatch adds its fields.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlainEvent {
    pub repo: String,
    pub sha: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangedOutputs {
    pub changed: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CoverageOutputs {
    pub has_changes: bool,
    pub markdown: String,
}

/// What an approval has once someone approved it. One that is rejected or
/// runs out of time has failed, and has nothing.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalOutputs {
    pub approved: bool,
    pub by: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EachOutputs {
    /// One for each element, once every element has ended.
    pub results: Vec<EachResult>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EachResult {
    pub key: String,
    pub state: Ended,
    pub out: Value,
    pub log: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Ended {
    Success,
    Failed,
    Skipped,
    Blocked,
}

/// What every step has for the steps next to it besides its outputs. The
/// three conditions are for `when`, as in `when = steps.build.failed`.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Reads {
    /// True for a step that ran and failed.
    pub failed: bool,
    /// True for a step that could not run, because one it reads failed or
    /// was blocked.
    pub blocked: bool,
    /// True once the step has ended, however it did.
    pub settled: bool,
    /// A link to the log of the step.
    pub log: String,
}

/// The states a step passes through, which are the arms a follower
/// matches on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Pending,
    Running,
    Success,
    Failed,
    /// Its `when` did not hold.
    Skipped,
    /// The step could not run, because one it reads failed or was blocked.
    Blocked,
    /// The step is a resource whose `ttl` passed.
    Expired,
}
