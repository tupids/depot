//! The API the panel calls, served to one connection.

use std::collections::HashSet;
use std::future::Future;
use std::iter;
use std::sync::Arc;

use axum::extract::State as Extract;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::header::ORIGIN;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum_extra::extract::CookieJar;
use brawl_server_api::{
    Api, Branch, Error, PullRequest, PullRequestState, Repositories, RepositoriesChange,
    RepositoriesServerShared, Repository, RepositoryChange, RepositoryId, RepositoryState,
    Sessions, SessionsServerShared, Side, Tag, User, Watch, Watchable,
};
use brawl_server_db::entity::{self, branch, pull_request, repository, tag};
use bytes::Bytes;
use futures::stream::BoxStream;
use futures::{SinkExt, StreamExt, future};
use remoc::RemoteSend;
use remoc::prelude::*;
use remoc::rtc::{Client, ServerShared};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use uuid::Uuid;

use crate::State;
use crate::auth::{self, Viewer};
use crate::ingest::{Changed, RepositoriesTopic, RepositoryTopic};

/// The clients of this server are web pages anyone can write, so everything one connection
/// can make the server hold is bounded. Calls carry an id at most, and a page has a few
/// watches open.
const MAX_MESSAGE: usize = 1024 * 1024;
const MAX_REQUEST: usize = 64 * 1024;
const MAX_PORTS: u32 = 256;
const CONNECT_QUEUE: u16 = 16;

/// Upgrades to the WebSocket every call of the panel travels over.
pub(crate) async fn connect(
    Extract(state): Extract<Arc<State>>,
    headers: HeaderMap,
    jar: CookieJar,
    upgrade: WebSocketUpgrade,
) -> Response {
    // A browser sends the session cookie with a WebSocket any page opens, and CORS does not
    // cover WebSockets. Only the panel's own pages may connect.
    let config = &state.config;
    let origin = headers.get(ORIGIN).and_then(|origin| origin.to_str().ok());
    let allowed = origin.is_some_and(|origin| {
        iter::once(&config.public_url)
            .chain(&config.allowed_origins)
            .any(|allowed| allowed.trim_end_matches('/') == origin)
    });
    if !allowed {
        return StatusCode::FORBIDDEN.into_response();
    }

    let session = jar
        .get(auth::SESSION)
        .map(|cookie| auth::hash(cookie.value()));

    upgrade
        .max_message_size(MAX_MESSAGE)
        .on_upgrade(move |socket| serve(state, session, socket))
}

async fn serve(state: Arc<State>, session: Option<String>, socket: WebSocket) {
    let (socket_tx, socket_rx) = socket.split();

    // remoc sends each of its packets as one binary message, and uses no other kind.
    let transport_tx = socket_tx
        .with(|packet: Bytes| future::ready(Ok::<_, axum::Error>(Message::Binary(packet))));
    let transport_rx = socket_rx.filter_map(|message| {
        future::ready(match message {
            Ok(Message::Binary(packet)) => Some(Ok(packet)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
    });

    let connection = Arc::new(Connection { state, session });
    let (sessions_server, mut sessions) =
        SessionsServerShared::<_, remoc::codec::Default>::new(connection.clone());
    let (repositories_server, mut repositories) =
        RepositoriesServerShared::<_, remoc::codec::Default>::new(connection);
    sessions.set_max_request_size(MAX_REQUEST);
    repositories.set_max_request_size(MAX_REQUEST);
    tokio::spawn(sessions_server.serve());
    tokio::spawn(repositories_server.serve());

    let cfg = remoc::Cfg {
        max_ports: MAX_PORTS,
        connect_queue: CONNECT_QUEUE,
        ..Default::default()
    };
    let api = Api {
        sessions,
        repositories,
    };
    let provided = remoc::Connect::framed(cfg, Box::pin(transport_tx), Box::pin(transport_rx))
        .provide(api)
        .await;
    if let Err(error) = provided {
        tracing::debug!(%error, "a connection ended before it was set up");
    }
}

struct Connection {
    state: Arc<State>,

    /// The hash of the session token the connection was opened with.
    session: Option<String>,
}

/// The caller learns only that the server failed. The reason goes to the log.
fn internal(error: impl std::fmt::Display) -> Error {
    tracing::error!(%error, "a call failed");

    Error::Internal
}

impl Connection {
    async fn viewer(&self) -> Result<Viewer, Error> {
        auth::viewer(&self.state, self.session.as_deref())
            .await
            .map_err(internal)
    }

    /// Starts sending the changes `messages` tell of to the caller. `messages` must have been
    /// subscribed to before the state the caller gets was read, so that no change made in
    /// between is lost.
    fn watch<W: Watching>(
        &self,
        viewer: Viewer,
        watching: W,
        messages: BoxStream<'static, W::Message>,
        state: W::State,
    ) -> Watch<W::State> {
        let (changes_tx, changes_rx) = rch::mpsc::channel();
        tokio::spawn(forward(
            self.state.clone(),
            self.session.clone(),
            viewer,
            watching,
            messages,
            changes_tx,
        ));

        Watch {
            state,
            changes: changes_rx,
        }
    }
}

impl Sessions for Connection {
    async fn current(&self) -> Result<Option<User>, Error> {
        let viewer = self.viewer().await?;

        Ok(viewer.user.map(|user| User {
            login: user.login,
            avatar_url: user.avatar_url,
        }))
    }

    async fn logout(&self) -> Result<(), Error> {
        if let Some(session) = &self.session {
            auth::sign_out(&self.state, session)
                .await
                .map_err(internal)?;
        }

        Ok(())
    }
}

impl Repositories for Connection {
    async fn list(&self) -> Result<Watch<Vec<Repository>>, Error> {
        let messages = self.state.events.subscribe(&RepositoriesTopic);
        let viewer = self.viewer().await?;
        let db = &self.state.db;

        // shortcut: this reads every repository and drops the ones the viewer cannot see.
        // Ask for the public ones and the viewer's own once a server has too many to list.
        let visible: Vec<repository::Model> = repository::Entity::find()
            .all(db)
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|repository| viewer.sees(repository))
            .collect();
        let shown = visible.iter().map(|repository| repository.id).collect();
        let state = visible.iter().map(shown_repository).collect();

        Ok(self.watch(viewer, ListWatch { shown }, messages, state))
    }

    async fn get(&self, id: RepositoryId) -> Result<Watch<RepositoryState>, Error> {
        let id = id.0;
        let messages = self.state.events.subscribe(&RepositoryTopic(id));
        let viewer = self.viewer().await?;
        let db = &self.state.db;

        let found = repository::Entity::find_by_id(id)
            .one(db)
            .await
            .map_err(internal)?
            .filter(|repository| viewer.sees(repository))
            .ok_or(Error::NotFound)?;
        let branches = branch::Entity::find()
            .filter(branch::Column::RepositoryId.eq(id))
            .all(db)
            .await
            .map_err(internal)?;
        let tags = tag::Entity::find()
            .filter(tag::Column::RepositoryId.eq(id))
            .all(db)
            .await
            .map_err(internal)?;
        let pull_requests = pull_request::Entity::find()
            .filter(pull_request::Column::RepositoryId.eq(id))
            .all(db)
            .await
            .map_err(internal)?;
        let state = RepositoryState {
            repository: shown_repository(&found),
            branches: branches.into_iter().map(shown_branch).collect(),
            tags: tags.into_iter().map(shown_tag).collect(),
            pull_requests: pull_requests.into_iter().map(shown_pull_request).collect(),
        };

        Ok(self.watch(viewer, RepositoryWatch { id }, messages, state))
    }
}

/// The meaning of one message on a topic for the caller of a watch.
enum Step<C> {
    Nothing,
    Change(C),

    /// The watched state is gone, or the caller may no longer see it.
    End,
}

/// Turns the messages of a topic into the changes of a watched state.
///
/// A message only names what changed. The value is read here and never taken from the
/// message, so a message that arrives late sends the newest value again and cannot bring an
/// old one back.
trait Watching: Send + 'static {
    type State: Watchable<Change: RemoteSend>;
    type Message: Send + 'static;

    fn step(
        &mut self,
        state: &State,
        viewer: &Viewer,
        message: Self::Message,
    ) -> impl Future<Output = anyhow::Result<Step<<Self::State as Watchable>::Change>>> + Send;
}

/// Sends changes to the caller until the caller drops the watch, the messages end, or the
/// viewer is no longer who they were when the watch began.
async fn forward<W: Watching>(
    state: Arc<State>,
    session: Option<String>,
    viewer: Viewer,
    mut watching: W,
    mut messages: BoxStream<'static, W::Message>,
    changes: rch::mpsc::Sender<<W::State as Watchable>::Change>,
) {
    let every = state.timing.recheck;
    let mut recheck = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    loop {
        tokio::select! {
            () = changes.closed() => return,
            _ = recheck.tick() => {
                // The caller watches again after this, and then gets the state its new
                // access allows.
                match auth::viewer(&state, session.as_deref()).await {
                    Ok(now) if now.same(&viewer) => {}
                    _ => return,
                }
            }
            message = messages.next() => {
                let Some(message) = message else {
                    return;
                };

                match watching.step(&state, &viewer, message).await {
                    Ok(Step::Nothing) => {}
                    Ok(Step::Change(change)) => {
                        if changes.send(change).await.is_err() {
                            return;
                        }
                    }
                    Ok(Step::End) => return,
                    Err(error) => {
                        tracing::warn!(%error, "a watch failed");

                        return;
                    }
                }
            }
        }
    }
}

/// The watch of the list of repositories. `shown` holds the ones the caller has been given,
/// so that a repository that is removed or turns private is taken away from exactly the
/// callers that had it.
struct ListWatch {
    shown: HashSet<Uuid>,
}

impl Watching for ListWatch {
    type State = Vec<Repository>;
    type Message = Uuid;

    async fn step(
        &mut self,
        state: &State,
        viewer: &Viewer,
        id: Uuid,
    ) -> anyhow::Result<Step<RepositoriesChange>> {
        let found = repository::Entity::find_by_id(id)
            .one(&state.db)
            .await?
            .filter(|repository| viewer.sees(repository));

        Ok(match found {
            Some(found) => {
                self.shown.insert(id);

                Step::Change(RepositoriesChange::Changed(shown_repository(&found)))
            }
            None if self.shown.remove(&id) => {
                Step::Change(RepositoriesChange::Removed(RepositoryId(id)))
            }
            None => Step::Nothing,
        })
    }
}

struct RepositoryWatch {
    id: Uuid,
}

impl Watching for RepositoryWatch {
    type State = RepositoryState;
    type Message = Changed;

    async fn step(
        &mut self,
        state: &State,
        viewer: &Viewer,
        what: Changed,
    ) -> anyhow::Result<Step<RepositoryChange>> {
        let id = self.id;
        let db = &state.db;

        // This is read for every message, so a repository that turned private stops
        // sending its branches to a viewer who may not see it any more.
        let found = repository::Entity::find_by_id(id)
            .one(db)
            .await?
            .filter(|repository| viewer.sees(repository));
        let Some(found) = found else {
            return Ok(Step::End);
        };

        let change = match what {
            Changed::Repository => RepositoryChange::Repository(shown_repository(&found)),
            Changed::Branch(name) => {
                let found = branch::Entity::find_by_id((id, name.clone()))
                    .one(db)
                    .await?;
                match found {
                    Some(found) => RepositoryChange::Branch(shown_branch(found)),
                    None => RepositoryChange::BranchRemoved { name },
                }
            }
            Changed::Tag(name) => {
                let found = tag::Entity::find_by_id((id, name.clone())).one(db).await?;
                match found {
                    Some(found) => RepositoryChange::Tag(shown_tag(found)),
                    None => RepositoryChange::TagRemoved { name },
                }
            }
            Changed::PullRequest(number) => {
                let found = pull_request::Entity::find_by_id((id, number as i64))
                    .one(db)
                    .await?;
                match found {
                    Some(found) => RepositoryChange::PullRequest(shown_pull_request(found)),
                    None => return Ok(Step::Nothing),
                }
            }
        };

        Ok(Step::Change(change))
    }
}

fn shown_repository(found: &repository::Model) -> Repository {
    Repository {
        id: RepositoryId(found.id),
        name: found.name.clone(),
        private: found.private,
    }
}

fn shown_branch(found: branch::Model) -> Branch {
    Branch {
        name: found.name,
        sha: found.sha,
    }
}

fn shown_tag(found: tag::Model) -> Tag {
    Tag {
        name: found.name,
        sha: found.sha,
    }
}

fn shown_pull_request(found: pull_request::Model) -> PullRequest {
    PullRequest {
        number: found.number as u64,
        title: found.title,
        state: match found.state {
            entity::PullRequestState::Draft => PullRequestState::Draft,
            entity::PullRequestState::Open => PullRequestState::Open,
            entity::PullRequestState::Closed => PullRequestState::Closed,
            entity::PullRequestState::Merged => PullRequestState::Merged,
        },
        base: Side {
            branch: found.base_branch,
            sha: found.base_sha,
        },
        head: Side {
            branch: found.head_branch,
            sha: found.head_sha,
        },
        merge_sha: found.merge_sha,
    }
}
