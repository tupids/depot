//! The values that cross between the brawl API and its panel.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RepositoryId(pub Uuid);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    pub id: RepositoryId,
    /// The name with its owner, as in `acme/website`.
    pub name: String,
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branch {
    pub name: String,
    pub sha: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    pub sha: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullRequestState {
    Draft,
    Open,
    Closed,
    Merged,
}

/// One side of a pull request: its branch, and the commit that branch is on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    pub branch: String,
    pub sha: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub state: PullRequestState,
    pub base: Side,
    pub head: Side,
    /// The forge makes the merge commit some time after the pull request changes.
    pub merge_sha: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryState {
    pub repository: Repository,
    pub branches: Vec<Branch>,
    pub tags: Vec<Tag>,
    pub pull_requests: Vec<PullRequest>,
}

/// A state that is kept up to date by applying the changes made to it.
///
/// A change holds the whole new value of what it changes, so applying one twice gives the
/// same state.
pub trait Watchable {
    type Change;

    fn apply(&mut self, change: Self::Change);
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepositoriesChange {
    /// A repository is new to the list, or one in it changed.
    Changed(Repository),
    Removed(RepositoryId),
}

impl Watchable for Vec<Repository> {
    type Change = RepositoriesChange;

    fn apply(&mut self, change: RepositoriesChange) {
        match change {
            RepositoriesChange::Changed(repository) => {
                match self.iter_mut().find(|old| old.id == repository.id) {
                    Some(old) => *old = repository,
                    None => self.push(repository),
                }
            }
            RepositoriesChange::Removed(id) => self.retain(|old| old.id != id),
        }
    }
}

/// A change to one repository. A repository that is removed has no change: its watch ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepositoryChange {
    Repository(Repository),
    Branch(Branch),
    BranchRemoved { name: String },
    Tag(Tag),
    TagRemoved { name: String },
    PullRequest(PullRequest),
}

impl Watchable for RepositoryState {
    type Change = RepositoryChange;

    fn apply(&mut self, change: RepositoryChange) {
        match change {
            RepositoryChange::Repository(repository) => self.repository = repository,
            RepositoryChange::Branch(branch) => {
                match self.branches.iter_mut().find(|old| old.name == branch.name) {
                    Some(old) => *old = branch,
                    None => self.branches.push(branch),
                }
            }
            RepositoryChange::BranchRemoved { name } => {
                self.branches.retain(|old| old.name != name)
            }
            RepositoryChange::Tag(tag) => {
                match self.tags.iter_mut().find(|old| old.name == tag.name) {
                    Some(old) => *old = tag,
                    None => self.tags.push(tag),
                }
            }
            RepositoryChange::TagRemoved { name } => self.tags.retain(|old| old.name != name),
            RepositoryChange::PullRequest(pull_request) => {
                let old = self
                    .pull_requests
                    .iter_mut()
                    .find(|old| old.number == pull_request.number);
                match old {
                    Some(old) => *old = pull_request,
                    None => self.pull_requests.push(pull_request),
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub login: String,
    pub avatar_url: String,
}
