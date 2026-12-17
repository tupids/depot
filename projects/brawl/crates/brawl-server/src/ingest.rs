//! Writes what a forge said into the primary database, and tells every copy of the server
//! what changed.

use std::time::Duration;

use anyhow::Context;
use brawl_server_db::entity::{
    PullRequestState, access, branch, delivery, pull_request, repository, tag,
};
use brawl_server_events::{Queue, Topic};
use chrono::Utc;
use sea_orm::ActiveValue::Set;
use sea_orm::sea_query::{Expr, OnConflict};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, SqlErr, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{State, webhook};

/// The facts a forge states about a repository with every event about it.
pub(crate) struct RepositoryFacts {
    pub(crate) github_id: u64,
    pub(crate) installation_id: u64,
    pub(crate) name: String,
    pub(crate) private: bool,
}

pub(crate) struct PullRequestFacts {
    pub(crate) number: u64,
    pub(crate) title: String,
    pub(crate) state: PullRequestState,
    pub(crate) base_branch: String,
    pub(crate) base_sha: String,
    pub(crate) head_branch: String,
    pub(crate) head_sha: String,
    pub(crate) merge_sha: Option<String>,
}

/// One thing a delivery changes. A `sha` of `None` is a branch or tag that was deleted.
pub(crate) enum Write {
    Repository(RepositoryFacts),
    RepositoryRemoved {
        github_id: u64,
    },

    InstallationRemoved {
        installation_id: u64,
    },

    Branch {
        repository: RepositoryFacts,
        name: String,
        sha: Option<String>,
    },

    Tag {
        repository: RepositoryFacts,
        name: String,
        sha: Option<String>,
    },

    PullRequest {
        repository: RepositoryFacts,
        pull_request: PullRequestFacts,
    },
}

/// The message on the topic of a repository. It names what to read again, and carries no
/// value, because messages can arrive in another order than the changes were made in.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Changed {
    Repository,
    Branch(String),
    Tag(String),
    PullRequest(u64),
}

/// Gets a [`Changed`] for everything that changes in one repository.
pub(crate) struct RepositoryTopic(pub(crate) Uuid);

impl Topic for RepositoryTopic {
    type Message = Changed;

    fn name(&self) -> String {
        format!("repository:{}", self.0)
    }
}

/// Gets the id of every repository that was added, changed or removed.
pub(crate) struct RepositoriesTopic;

impl Topic for RepositoriesTopic {
    type Message = Uuid;

    fn name(&self) -> String {
        "repositories".to_owned()
    }
}

/// A webhook delivery of GitHub, as it was received.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct DeliveryJob {
    /// The id GitHub gave the delivery.
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) body: String,
}

/// The deliveries that are received and not applied yet. The webhook route only puts a
/// delivery here, so GitHub gets its answer at once and no delivery is lost to a server
/// that stops while it applies one.
pub(crate) struct Deliveries;

impl Queue for Deliveries {
    type Job = DeliveryJob;

    const NAME: &'static str = "deliveries";
}

/// The time a server has to apply one delivery before another copy tries it.
const LEASE: Duration = Duration::from_secs(60);

pub(crate) async fn work(state: &State) {
    state
        .events
        .work(Deliveries, LEASE, |job| deliver(state, job))
        .await;
}

/// Applies a delivery once, and tells every copy of the server what it changed.
///
/// The queue can hand the same delivery out twice, and GitHub can send one again. An old
/// delivery applied a second time would move a branch back, so the `deliveries` table
/// remembers each one.
async fn deliver(state: &State, job: DeliveryJob) -> anyhow::Result<()> {
    // A payload this build cannot read is kept, so a later build can read it from the table.
    let read = webhook::writes(&job.kind, job.body.as_bytes());
    if let Err(error) = &read {
        tracing::warn!(delivery = job.id, kind = job.kind, %error, "cannot read a delivery");
    }

    let unread = read.is_err().then_some(job.body);
    let writes = read.unwrap_or_default();

    let transaction = state.db.begin().await?;
    let new = delivery::ActiveModel {
        id: Set(job.id.clone()),
        kind: Set(job.kind),
        payload: Set(unread),
        unpublished: Set(None),
        received_at: Set(Utc::now()),
    };
    let inserted = delivery::Entity::insert(new)
        .exec_without_returning(&transaction)
        .await;
    let owed = match inserted {
        Ok(_) => {
            let mut changed = Vec::new();
            for write in writes {
                apply(&transaction, write, &mut changed).await?;
            }

            // The messages are written with the rows they are about. A server that stops
            // after the commit leaves them here, and the next try sends them.
            if !changed.is_empty() {
                let unpublished = serde_json::to_string(&changed)?;
                owe(&transaction, &job.id, Some(unpublished)).await?;
            }

            transaction.commit().await?;

            changed
        }
        // The delivery has a row already. An insert that ignores the conflict cannot tell,
        // because MySQL counts the row it left alone as one it wrote.
        Err(error) if matches!(error.sql_err(), Some(SqlErr::UniqueConstraintViolation(_))) => {
            transaction.rollback().await?;
            let applied = delivery::Entity::find_by_id(job.id.as_str())
                .one(&state.db)
                .await?
                .context("a delivery that was applied has no row")?;
            match applied.unpublished {
                Some(owed) => serde_json::from_str(&owed)?,
                None => return Ok(()),
            }
        }
        Err(error) => return Err(error.into()),
    };

    if owed.is_empty() {
        return Ok(());
    }

    for (repository, what) in &owed {
        state
            .events
            .publish(&RepositoryTopic(*repository), what)
            .await?;
        if matches!(what, Changed::Repository) {
            state.events.publish(&RepositoriesTopic, repository).await?;
        }
    }

    owe(&state.db, &job.id, None).await?;

    Ok(())
}

/// Sets the messages the delivery `id` still owes the other copies of the server.
async fn owe(
    db: &impl ConnectionTrait,
    id: &str,
    unpublished: Option<String>,
) -> Result<(), DbErr> {
    delivery::Entity::update_many()
        .col_expr(delivery::Column::Unpublished, Expr::value(unpublished))
        .filter(delivery::Column::Id.eq(id))
        .exec(db)
        .await?;

    Ok(())
}

async fn apply(
    db: &impl ConnectionTrait,
    write: Write,
    changed: &mut Vec<(Uuid, Changed)>,
) -> Result<(), DbErr> {
    match write {
        Write::Repository(facts) => {
            repository(db, facts, changed).await?;
        }
        Write::RepositoryRemoved { github_id } => {
            let found = repository::Entity::find()
                .filter(repository::Column::GithubId.eq(github_id as i64))
                .one(db)
                .await?;
            if let Some(found) = found {
                remove(db, found.id, changed).await?;
            }
        }
        Write::InstallationRemoved { installation_id } => {
            let found = repository::Entity::find()
                .filter(repository::Column::InstallationId.eq(installation_id as i64))
                .all(db)
                .await?;
            for found in found {
                remove(db, found.id, changed).await?;
            }
        }
        Write::Branch {
            repository: facts,
            name,
            sha,
        } => {
            let id = repository(db, facts, changed).await?;
            match sha {
                Some(sha) => {
                    let stored = branch::ActiveModel {
                        repository_id: Set(id),
                        name: Set(name.clone()),
                        sha: Set(sha),
                    };
                    let key = [branch::Column::RepositoryId, branch::Column::Name];
                    branch::Entity::insert(stored)
                        .on_conflict(
                            OnConflict::columns(key)
                                .update_column(branch::Column::Sha)
                                .to_owned(),
                        )
                        .exec_without_returning(db)
                        .await?;
                }
                None => {
                    branch::Entity::delete_by_id((id, name.clone()))
                        .exec(db)
                        .await?;
                }
            }

            changed.push((id, Changed::Branch(name)));
        }
        Write::Tag {
            repository: facts,
            name,
            sha,
        } => {
            let id = repository(db, facts, changed).await?;
            match sha {
                Some(sha) => {
                    let stored = tag::ActiveModel {
                        repository_id: Set(id),
                        name: Set(name.clone()),
                        sha: Set(sha),
                    };
                    let key = [tag::Column::RepositoryId, tag::Column::Name];
                    tag::Entity::insert(stored)
                        .on_conflict(
                            OnConflict::columns(key)
                                .update_column(tag::Column::Sha)
                                .to_owned(),
                        )
                        .exec_without_returning(db)
                        .await?;
                }
                None => {
                    tag::Entity::delete_by_id((id, name.clone()))
                        .exec(db)
                        .await?;
                }
            }

            changed.push((id, Changed::Tag(name)));
        }
        Write::PullRequest {
            repository: facts,
            pull_request,
        } => {
            let id = repository(db, facts, changed).await?;
            let stored = pull_request::ActiveModel {
                repository_id: Set(id),
                number: Set(pull_request.number as i64),
                title: Set(pull_request.title),
                state: Set(pull_request.state),
                base_branch: Set(pull_request.base_branch),
                base_sha: Set(pull_request.base_sha),
                head_branch: Set(pull_request.head_branch),
                head_sha: Set(pull_request.head_sha),
                merge_sha: Set(pull_request.merge_sha),
            };
            let key = [
                pull_request::Column::RepositoryId,
                pull_request::Column::Number,
            ];
            let facts = [
                pull_request::Column::Title,
                pull_request::Column::State,
                pull_request::Column::BaseBranch,
                pull_request::Column::BaseSha,
                pull_request::Column::HeadBranch,
                pull_request::Column::HeadSha,
                pull_request::Column::MergeSha,
            ];
            pull_request::Entity::insert(stored)
                .on_conflict(OnConflict::columns(key).update_columns(facts).to_owned())
                .exec_without_returning(db)
                .await?;
            changed.push((id, Changed::PullRequest(pull_request.number)));
        }
    }

    Ok(())
}

/// Makes the row of a repository say what the forge says, and returns its id. Every event
/// about a repository carries these facts, so a missed event about the repository itself is
/// made up for by the next event of any kind.
async fn repository(
    db: &impl ConnectionTrait,
    facts: RepositoryFacts,
    changed: &mut Vec<(Uuid, Changed)>,
) -> Result<Uuid, DbErr> {
    let github_id = facts.github_id as i64;
    let installation_id = facts.installation_id as i64;
    let found = repository::Entity::find()
        .filter(repository::Column::GithubId.eq(github_id))
        .one(db)
        .await?;
    let same = found.as_ref().is_some_and(|found| {
        found.name == facts.name
            && found.private == facts.private
            && found.installation_id == installation_id
    });
    if let Some(found) = found
        && same
    {
        return Ok(found.id);
    }

    // The id is only used for a repository that has no row yet.
    let stored = repository::ActiveModel {
        id: Set(Uuid::now_v7()),
        github_id: Set(github_id),
        installation_id: Set(installation_id),
        name: Set(facts.name),
        private: Set(facts.private),
    };
    let facts = [
        repository::Column::InstallationId,
        repository::Column::Name,
        repository::Column::Private,
    ];
    repository::Entity::insert(stored)
        .on_conflict(
            OnConflict::column(repository::Column::GithubId)
                .update_columns(facts)
                .to_owned(),
        )
        .exec_without_returning(db)
        .await?;

    // The row is read by its GitHub id because MySQL cannot return what an insert wrote,
    // and the id above is not the id of a row that was there already.
    let stored = repository::Entity::find()
        .filter(repository::Column::GithubId.eq(github_id))
        .one(db)
        .await?
        .ok_or_else(|| DbErr::RecordNotFound("a repository that was stored has no row".into()))?;
    changed.push((stored.id, Changed::Repository));

    Ok(stored.id)
}

async fn remove(
    db: &impl ConnectionTrait,
    id: Uuid,
    changed: &mut Vec<(Uuid, Changed)>,
) -> Result<(), DbErr> {
    branch::Entity::delete_many()
        .filter(branch::Column::RepositoryId.eq(id))
        .exec(db)
        .await?;
    tag::Entity::delete_many()
        .filter(tag::Column::RepositoryId.eq(id))
        .exec(db)
        .await?;
    pull_request::Entity::delete_many()
        .filter(pull_request::Column::RepositoryId.eq(id))
        .exec(db)
        .await?;
    access::Entity::delete_many()
        .filter(access::Column::RepositoryId.eq(id))
        .exec(db)
        .await?;
    repository::Entity::delete_by_id(id).exec(db).await?;
    changed.push((id, Changed::Repository));

    Ok(())
}
