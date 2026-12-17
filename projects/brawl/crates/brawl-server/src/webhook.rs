//! The address GitHub sends the events of the GitHub App to.

use std::sync::Arc;

use anyhow::{Context, bail};
use axum::extract::State as Extract;
use axum::http::{HeaderMap, StatusCode};
use brawl_server_db::entity::PullRequestState;
use bytes::Bytes;
use hmac::{Hmac, KeyInit, Mac};
use octocrab::models::webhook_events::payload::{
    InstallationRepositoriesWebhookEventAction, InstallationWebhookEventAction,
    RepositoryWebhookEventAction,
};
use octocrab::models::webhook_events::{
    InstallationEventRepository, WebhookEvent, WebhookEventPayload,
};
use octocrab::models::{IssueState, Repository};
use secrecy::ExposeSecret;
use sha2::Sha256;

use crate::State;
use crate::ingest::{Deliveries, DeliveryJob, PullRequestFacts, RepositoryFacts, Write};

/// The events that change what brawl keeps. Every other kind is answered and dropped.
const HANDLED: [&str; 5] = [
    "installation",
    "installation_repositories",
    "repository",
    "push",
    "pull_request",
];

pub(crate) async fn webhook(
    Extract(state): Extract<Arc<State>>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let signed = header("x-hub-signature-256").is_some_and(|signature| {
        signed(
            state.config.forge.github().webhook_secret.expose_secret(),
            &body,
            signature,
        )
    });
    if !signed {
        return StatusCode::UNAUTHORIZED;
    }

    let Some(kind) = header("x-github-event") else {
        return StatusCode::BAD_REQUEST;
    };

    let Some(id) = header("x-github-delivery") else {
        return StatusCode::BAD_REQUEST;
    };

    if !HANDLED.contains(&kind) {
        return StatusCode::OK;
    }

    let Ok(body) = String::from_utf8(body.into()) else {
        return StatusCode::BAD_REQUEST;
    };

    let job = DeliveryJob {
        id: id.to_owned(),
        kind: kind.to_owned(),
        body,
    };
    match state.events.enqueue(Deliveries, &job).await {
        Ok(()) => StatusCode::ACCEPTED,
        Err(error) => {
            tracing::error!(delivery = id, kind, %error, "cannot keep a delivery");

            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// True if `signature`, the `X-Hub-Signature-256` header, is the HMAC of `body` under `secret`.
fn signed(secret: &str, body: &[u8], signature: &str) -> bool {
    let Some(signature) = signature.strip_prefix("sha256=") else {
        return false;
    };

    let Ok(signature) = hex::decode(signature) else {
        return false;
    };

    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };

    mac.update(body);

    // `verify_slice` compares in constant time.
    mac.verify_slice(&signature).is_ok()
}

/// The changes a delivery of `kind` with this `body` makes.
pub(crate) fn writes(kind: &str, body: &[u8]) -> anyhow::Result<Vec<Write>> {
    let event = WebhookEvent::try_from_header_and_body(kind, body)?;
    let installation = event
        .installation
        .as_ref()
        .map(|installation| installation.id().0);
    let facts = |repository: &Option<Repository>| -> anyhow::Result<RepositoryFacts> {
        let repository = repository.as_ref().context("no repository")?;

        Ok(RepositoryFacts {
            github_id: repository.id.0,
            installation_id: installation.context("no installation")?,
            name: repository.full_name.clone().context("no full name")?,
            private: repository.private.context("no visibility")?,
        })
    };
    let listed = |repository: &InstallationEventRepository| -> anyhow::Result<Write> {
        Ok(Write::Repository(RepositoryFacts {
            github_id: repository.id.0,
            installation_id: installation.context("no installation")?,
            name: repository.full_name.clone(),
            private: repository.private,
        }))
    };

    match event.specific {
        WebhookEventPayload::Installation(payload) => match payload.action {
            InstallationWebhookEventAction::Created => {
                payload.repositories.iter().flatten().map(listed).collect()
            }
            InstallationWebhookEventAction::Deleted => Ok(vec![Write::InstallationRemoved {
                installation_id: installation.context("no installation")?,
            }]),
            _ => Ok(Vec::new()),
        },
        WebhookEventPayload::InstallationRepositories(payload) => match payload.action {
            InstallationRepositoriesWebhookEventAction::Added => {
                payload.repositories_added.iter().map(listed).collect()
            }
            InstallationRepositoriesWebhookEventAction::Removed => Ok(payload
                .repositories_removed
                .iter()
                .map(|repository| Write::RepositoryRemoved {
                    github_id: repository.id.0,
                })
                .collect()),
            _ => Ok(Vec::new()),
        },
        WebhookEventPayload::Repository(payload) => match payload.action {
            RepositoryWebhookEventAction::Deleted => {
                let repository = event.repository.as_ref().context("no repository")?;

                Ok(vec![Write::RepositoryRemoved {
                    github_id: repository.id.0,
                }])
            }
            _ => Ok(vec![Write::Repository(facts(&event.repository)?)]),
        },
        WebhookEventPayload::Push(payload) => {
            let repository = facts(&event.repository)?;
            let sha = (!payload.deleted).then_some(payload.after);

            if let Some(name) = payload.r#ref.strip_prefix("refs/heads/") {
                Ok(vec![Write::Branch {
                    repository,
                    name: name.to_owned(),
                    sha,
                }])
            } else if let Some(name) = payload.r#ref.strip_prefix("refs/tags/") {
                Ok(vec![Write::Tag {
                    repository,
                    name: name.to_owned(),
                    sha,
                }])
            } else {
                Ok(Vec::new())
            }
        }
        WebhookEventPayload::PullRequest(payload) => {
            let pull_request = payload.pull_request;
            let state = if pull_request.merged_at.is_some() {
                PullRequestState::Merged
            } else if pull_request.state == Some(IssueState::Closed) {
                PullRequestState::Closed
            } else if pull_request.draft == Some(true) {
                PullRequestState::Draft
            } else {
                PullRequestState::Open
            };

            Ok(vec![Write::PullRequest {
                repository: facts(&event.repository)?,
                pull_request: PullRequestFacts {
                    number: pull_request.number,
                    title: pull_request.title.unwrap_or_default(),
                    state,
                    base_branch: pull_request.base.ref_field,
                    base_sha: pull_request.base.sha,
                    head_branch: pull_request.head.ref_field,
                    head_sha: pull_request.head.sha,
                    merge_sha: pull_request.merge_commit_sha,
                },
            }])
        }
        _ => bail!("`{kind}` has a payload of another kind"),
    }
}
