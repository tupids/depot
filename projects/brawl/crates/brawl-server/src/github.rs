//! The questions brawl asks GitHub as a signed-in user.

use std::collections::HashMap;

use brawl_server_db::entity::Permission;
use octocrab::Octocrab;
use octocrab::models::Author;
use serde::Deserialize;

use crate::State;

/// The most GitHub gives in one page.
const PAGE: usize = 100;

#[derive(Deserialize)]
struct Installations {
    installations: Vec<Installation>,
}

#[derive(Deserialize)]
struct Installation {
    id: u64,
}

#[derive(Deserialize)]
struct Repositories {
    repositories: Vec<Repository>,
}

#[derive(Deserialize)]
struct Repository {
    id: u64,
    #[serde(default)]
    permissions: Permissions,
}

#[derive(Default, Deserialize)]
struct Permissions {
    #[serde(default)]
    admin: bool,
    #[serde(default)]
    push: bool,
}

fn client(state: &State, token: &str) -> octocrab::Result<Octocrab> {
    Octocrab::builder()
        .base_uri(state.config.forge.github().api_url.as_str())?
        .user_access_token(token.to_owned())
        .build_with_reqwest(state.http.clone())
}

pub(crate) async fn user(state: &State, token: &str) -> octocrab::Result<Author> {
    client(state, token)?.current().user().await
}

/// The repositories the user of `token` can read through the GitHub App, by their GitHub id.
/// GitHub lists a repository here only if both the user and the App can reach it.
pub(crate) async fn reachable(
    state: &State,
    token: &str,
) -> octocrab::Result<HashMap<u64, Permission>> {
    let client = client(state, token)?;
    let mut installations = Vec::new();
    for page in 1.. {
        let parameters = [("per_page", PAGE), ("page", page)];
        let got: Installations = client.get("/user/installations", Some(&parameters)).await?;
        let last = got.installations.len() < PAGE;
        installations.extend(got.installations);
        if last {
            break;
        }
    }

    let mut reachable = HashMap::new();
    for installation in installations {
        let route = format!("/user/installations/{}/repositories", installation.id);
        for page in 1.. {
            let parameters = [("per_page", PAGE), ("page", page)];
            let got: Repositories = client.get(&route, Some(&parameters)).await?;
            let last = got.repositories.len() < PAGE;
            for repository in got.repositories {
                let permission = if repository.permissions.admin {
                    Permission::Admin
                } else if repository.permissions.push {
                    Permission::Write
                } else {
                    Permission::Read
                };
                reachable.insert(repository.id, permission);
            }

            if last {
                break;
            }
        }
    }

    Ok(reachable)
}

/// True if GitHub refused the token itself, which a new token can fix and a retry cannot.
pub(crate) fn unauthorized(error: &octocrab::Error) -> bool {
    matches!(
        error,
        octocrab::Error::GitHub { source, .. } if source.status_code.as_u16() == 401
    )
}
