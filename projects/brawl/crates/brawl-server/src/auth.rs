//! Signing in with GitHub, sessions, and what a caller may see.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Context;
use axum::extract::{Query, State as Extract};
use axum::http::StatusCode;
use axum::http::header::SET_COOKIE;
use axum::response::{AppendHeaders, IntoResponse, Redirect, Response};
use axum_extra::extract::CookieJar;
use brawl_server_db::entity::{access, repository, session, user};
use chrono::{TimeDelta, Utc};
use futures::FutureExt;
use futures::future::BoxFuture;
use oauth2::basic::BasicClient;
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet,
    HttpClientError, HttpRequest, HttpResponse, RedirectUrl, RefreshToken, RequestTokenError,
    TokenResponse, TokenUrl,
};
use sea_orm::ActiveValue::Set;
use sea_orm::sea_query::{Expr, OnConflict};
use sea_orm::{ColumnTrait, DbErr, EntityTrait, QueryFilter, TransactionTrait};
use secrecy::ExposeSecret;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{State, github};

/// The `__Host-` prefix makes a browser refuse the cookie unless it is `Secure`, has the path
/// `/` and no domain, so another site under the same parent domain cannot set it.
pub(crate) const SESSION: &str = "__Host-brawl-session";
const OAUTH_STATE: &str = "__Host-brawl-oauth-state";

const SESSION_AGE: TimeDelta = TimeDelta::days(30);
const OAUTH_STATE_AGE: TimeDelta = TimeDelta::minutes(10);

type OAuth = BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

fn oauth(state: &State) -> anyhow::Result<OAuth> {
    let app = state.config.forge.github();
    let github = app.url.trim_end_matches('/');
    let public = state.config.public_url.trim_end_matches('/');

    Ok(BasicClient::new(ClientId::new(app.client_id.clone()))
        .set_client_secret(ClientSecret::new(
            app.client_secret.expose_secret().to_owned(),
        ))
        .set_auth_uri(AuthUrl::new(format!("{github}/login/oauth/authorize"))?)
        .set_token_uri(TokenUrl::new(format!("{github}/login/oauth/access_token"))?)
        .set_redirect_uri(RedirectUrl::new(format!("{public}/auth/github/callback"))?))
}

fn cookie(name: &str, value: &str, age: TimeDelta) -> String {
    format!(
        "{name}={value}; Max-Age={}; Path=/; HttpOnly; Secure; SameSite=Lax",
        age.num_seconds()
    )
}

/// The SHA-256 of a session token, which is what the `sessions` table is keyed by.
pub(crate) fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn internal(error: anyhow::Error) -> StatusCode {
    tracing::error!(?error, "cannot sign in");

    StatusCode::INTERNAL_SERVER_ERROR
}

/// Sends the browser to GitHub to sign in.
pub(crate) async fn start(Extract(state): Extract<Arc<State>>) -> Result<Response, StatusCode> {
    let oauth = oauth(&state).map_err(internal)?;
    let (url, csrf) = oauth.authorize_url(CsrfToken::new_random).url();

    // GitHub hands `state` back to the callback, which accepts it only from the browser that
    // holds this cookie. Without it a link could sign someone in to another person's account.
    let remember = cookie(OAUTH_STATE, csrf.secret(), OAUTH_STATE_AGE);

    Ok(([(SET_COOKIE, remember)], Redirect::to(url.as_str())).into_response())
}

#[derive(Deserialize)]
pub(crate) struct Callback {
    code: String,
    state: String,
}

/// GitHub sends the browser back here after the sign-in.
pub(crate) async fn callback(
    Extract(state): Extract<Arc<State>>,
    jar: CookieJar,
    Query(callback): Query<Callback>,
) -> Result<Response, StatusCode> {
    let expected = jar.get(OAUTH_STATE).ok_or(StatusCode::BAD_REQUEST)?;
    if expected.value() != callback.state {
        return Err(StatusCode::BAD_REQUEST);
    }

    let token = sign_in(&state, callback.code).await.map_err(|error| {
        // The debug form of the error has its causes, and the plain one only says `Other`.
        tracing::warn!(?error, "a sign-in failed");

        StatusCode::BAD_GATEWAY
    })?;
    let cookies = AppendHeaders([
        (SET_COOKIE, cookie(SESSION, &token, SESSION_AGE)),
        (SET_COOKIE, cookie(OAUTH_STATE, "", TimeDelta::zero())),
    ]);
    let panel = format!("{}/", state.config.public_url.trim_end_matches('/'));

    Ok((cookies, Redirect::to(&panel)).into_response())
}

/// What oauth2 sends its requests with: the server's own HTTP client. oauth2 5 has a client
/// of its own only for reqwest 0.12.
fn sender(
    http: &reqwest::Client,
) -> impl Fn(HttpRequest) -> BoxFuture<'static, Result<HttpResponse, HttpClientError<reqwest::Error>>>
{
    let http = http.clone();

    move |request| {
        let http = http.clone();

        async move {
            let request = request.try_into().map_err(Box::new)?;
            let response = http.execute(request).await.map_err(Box::new)?;
            let mut answer = axum::http::Response::builder().status(response.status());
            for (name, value) in response.headers() {
                answer = answer.header(name, value);
            }

            let body = response.bytes().await.map_err(Box::new)?;

            Ok(answer.body(body.to_vec())?)
        }
        .boxed()
    }
}

/// Trades the `code` of a sign-in for a session, and returns the token of that session.
async fn sign_in(state: &State, code: String) -> anyhow::Result<String> {
    let tokens = oauth(state)?
        .exchange_code(AuthorizationCode::new(code))
        .request_async(&sender(&state.http))
        .await
        .context("GitHub did not accept the code")?;
    let forge_token = tokens.access_token().secret().clone();
    let author = github::user(state, &forge_token).await?;

    let db = &state.db;
    let stored = user::ActiveModel {
        // The id is only used for a user who has no row yet.
        id: Set(Uuid::now_v7()),
        github_id: Set(author.id.0 as i64),
        login: Set(author.login),
        avatar_url: Set(author.avatar_url.to_string()),
        access_checked_at: Set(None),
    };
    let shown = [user::Column::Login, user::Column::AvatarUrl];
    user::Entity::insert(stored)
        .on_conflict(
            OnConflict::column(user::Column::GithubId)
                .update_columns(shown)
                .to_owned(),
        )
        .exec_without_returning(db)
        .await?;

    // The row is read by its GitHub id because MySQL cannot return what an insert wrote,
    // and the id above is not the id of a row that was there already.
    let mut user = user::Entity::find()
        .filter(user::Column::GithubId.eq(author.id.0 as i64))
        .one(db)
        .await?
        .context("a user that was stored has no row")?;
    let token = hex::encode(rand::random::<[u8; 32]>());
    let stored = session::ActiveModel {
        token_hash: Set(hash(&token)),
        user_id: Set(user.id),
        forge_token: Set(forge_token),
        forge_refresh_token: Set(tokens.refresh_token().map(|token| token.secret().clone())),
        expires_at: Set(Utc::now() + SESSION_AGE),
    };
    let mut session = session::Entity::insert(stored)
        .exec_with_returning(db)
        .await?;

    // A failure here leaves the user signed in with no private repositories, and the first
    // call asks GitHub again.
    if let Err(error) = refresh(state, &mut session, &mut user).await {
        tracing::warn!(?error, "cannot read what a user can reach");
    }

    Ok(token)
}

/// Who a call is made by, and the repositories GitHub lets them reach.
pub(crate) struct Viewer {
    pub(crate) user: Option<user::Model>,
    access: HashSet<Uuid>,
}

impl Viewer {
    fn anonymous() -> Self {
        Viewer {
            user: None,
            access: HashSet::new(),
        }
    }

    pub(crate) fn sees(&self, repository: &repository::Model) -> bool {
        !repository.private || self.access.contains(&repository.id)
    }

    /// True if `other` is the same user with the same access.
    pub(crate) fn same(&self, other: &Viewer) -> bool {
        let user = |viewer: &Viewer| viewer.user.as_ref().map(|user| user.id);

        user(self) == user(other) && self.access == other.access
    }
}

/// The viewer behind the session with the token hash `session`. This is read on every call,
/// because a connection stays open long after the session ended or access was taken away.
pub(crate) async fn viewer(state: &State, session: Option<&str>) -> anyhow::Result<Viewer> {
    let Some(session) = session else {
        return Ok(Viewer::anonymous());
    };

    let db = &state.db;
    let found = session::Entity::find_by_id(session).one(db).await?;
    let Some(mut session) = found else {
        return Ok(Viewer::anonymous());
    };

    let now = Utc::now();
    if session.expires_at < now {
        sign_out(state, &session.token_hash).await?;

        return Ok(Viewer::anonymous());
    }

    let mut user = user::Entity::find_by_id(session.user_id)
        .one(db)
        .await?
        .context("a session has no user")?;
    let stale = user.access_checked_at.is_none_or(|checked| {
        (now - checked)
            .to_std()
            .is_ok_and(|age| age > state.timing.access_age)
    });
    if stale {
        match refresh(state, &mut session, &mut user).await {
            Ok(true) => {}
            Ok(false) => {
                sign_out(state, &session.token_hash).await?;

                return Ok(Viewer::anonymous());
            }
            // shortcut: while GitHub cannot be reached the last known access stays in use.
            // Refuse private repositories here instead if that window has to be closed.
            Err(error) => tracing::warn!(?error, "cannot read what a user can reach"),
        }
    }

    let access = access::Entity::find()
        .filter(access::Column::UserId.eq(user.id))
        .all(db)
        .await?
        .into_iter()
        .map(|access| access.repository_id)
        .collect();

    Ok(Viewer {
        user: Some(user),
        access,
    })
}

/// Reads from GitHub what `user` can reach and replaces their `Access` rows with it. This
/// returns false if GitHub no longer accepts the tokens of the session.
async fn refresh(
    state: &State,
    session: &mut session::Model,
    user: &mut user::Model,
) -> anyhow::Result<bool> {
    let db = &state.db;
    let reachable = match github::reachable(state, &session.forge_token).await {
        Err(error) if github::unauthorized(&error) => {
            let Some(refresh) = session.forge_refresh_token.clone() else {
                return Ok(false);
            };

            let tokens = oauth(state)?
                .exchange_refresh_token(&RefreshToken::new(refresh))
                .request_async(&sender(&state.http))
                .await;
            let tokens = match tokens {
                Ok(tokens) => tokens,
                Err(RequestTokenError::ServerResponse(_)) => return Ok(false),
                Err(error) => return Err(error).context("cannot refresh a GitHub token"),
            };

            session.forge_token = tokens.access_token().secret().clone();
            session.forge_refresh_token =
                tokens.refresh_token().map(|token| token.secret().clone());
            session::Entity::update_many()
                .col_expr(
                    session::Column::ForgeToken,
                    Expr::value(session.forge_token.clone()),
                )
                .col_expr(
                    session::Column::ForgeRefreshToken,
                    Expr::value(session.forge_refresh_token.clone()),
                )
                .filter(session::Column::TokenHash.eq(session.token_hash.as_str()))
                .exec(db)
                .await?;

            match github::reachable(state, &session.forge_token).await {
                Err(error) if github::unauthorized(&error) => return Ok(false),
                reachable => reachable?,
            }
        }
        reachable => reachable?,
    };

    let known = if reachable.is_empty() {
        Vec::new()
    } else {
        let ids: Vec<i64> = reachable.keys().map(|id| *id as i64).collect();

        repository::Entity::find()
            .filter(repository::Column::GithubId.is_in(ids))
            .all(db)
            .await?
    };

    let transaction = db.begin().await?;
    access::Entity::delete_many()
        .filter(access::Column::UserId.eq(user.id))
        .exec(&transaction)
        .await?;
    for repository in known {
        let reached = access::ActiveModel {
            user_id: Set(user.id),
            repository_id: Set(repository.id),
            permission: Set(reachable[&(repository.github_id as u64)]),
        };
        access::Entity::insert(reached)
            .exec_without_returning(&transaction)
            .await?;
    }

    user.access_checked_at = Some(Utc::now());
    user::Entity::update_many()
        .col_expr(
            user::Column::AccessCheckedAt,
            Expr::value(user.access_checked_at),
        )
        .filter(user::Column::Id.eq(user.id))
        .exec(&transaction)
        .await?;
    transaction.commit().await?;

    Ok(true)
}

/// Ends the session with the token hash `session`.
pub(crate) async fn sign_out(state: &State, session: &str) -> Result<(), DbErr> {
    session::Entity::delete_by_id(session)
        .exec(&state.db)
        .await?;

    Ok(())
}
