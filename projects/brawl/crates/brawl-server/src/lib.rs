//! The server of brawl.

mod api;
mod auth;
mod config;
mod github;
mod ingest;
mod listen;
mod webhook;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::Context;
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{any, get, post};
use brawl_server_db::DatabaseConnection;
use brawl_server_events::Events;
use brawl_server_events_db::DbEvents;
use brawl_server_schema::Schema;
use brawl_server_schema::seaorm::SeaOrmSchema;
use educe::Educe;
use sea_orm::DbErr;
use secrecy::ExposeSecret;

pub use crate::config::{
    Config, Database, EventsService, Flags, Forge, GithubApp, Listener, OrPath, Outgoing,
    OutgoingTls, Services, Settings, Tls,
};
pub use crate::listen::serve;

/// The waits of a running server. A test shortens them, and `default` is what `serve` uses.
#[derive(Clone, Debug, Educe)]
#[educe(Default)]
pub struct Timing {
    /// The time between two reads of new events from a database, which is how late a page
    /// can learn of a change.
    #[educe(Default(expression = Duration::from_secs(1)))]
    pub events_refresh: Duration,

    /// The age at which the repositories a user can reach are asked from GitHub again.
    /// Access that GitHub took away is gone here within this time.
    #[educe(Default(expression = Duration::from_secs(5 * 60)))]
    pub access_age: Duration,

    /// The time between two checks that the viewer of a watch may still see what it watches.
    #[educe(Default(expression = Duration::from_secs(60)))]
    pub recheck: Duration,
}

/// The services a server runs against, each with its schema.
pub struct Opened {
    pub db: OpenedDb<brawl_server_db::Migrator>,
    pub events: OpenedEvents,
}

/// A database as opened, with the schema that the migrations of `M` give it.
pub struct OpenedDb<M> {
    pub connection: DatabaseConnection,
    pub schema: SeaOrmSchema<M>,
}

/// The events service as opened, with a variant for each `kind` of [`EventsService`]. Its
/// schema is the schema of that backend.
pub enum OpenedEvents {
    Db(OpenedDb<brawl_server_events_db::Migrator>),
}

impl Services {
    pub async fn open(&self) -> anyhow::Result<Opened> {
        let primary = self.db.url.expose_secret();
        let connection = brawl_server_db::connect(primary)
            .await
            .context("cannot connect to the primary database")?;
        let events = match &self.events {
            EventsService::Db { url } => {
                let connection = match url.as_ref().map(ExposeSecret::expose_secret) {
                    Some(url) if url != primary => brawl_server_events_db::connect(url)
                        .await
                        .context("cannot connect to the events database")?,
                    _ => connection.clone(),
                };

                OpenedEvents::Db(OpenedDb {
                    schema: brawl_server_events_db::schema(
                        "the events database",
                        connection.clone(),
                    ),
                    connection,
                })
            }
        };

        Ok(Opened {
            db: OpenedDb {
                schema: brawl_server_db::schema("the primary database", connection.clone()),
                connection,
            },
            events,
        })
    }
}

impl OpenedEvents {
    /// Starts the backend, which needs a schema the build runs against.
    pub async fn start(&self, timing: &Timing) -> anyhow::Result<Events> {
        match self {
            OpenedEvents::Db(db) => {
                let events = DbEvents::start(db.connection.clone(), timing.events_refresh).await?;

                Ok(Events::new(events))
            }
        }
    }
}

impl Schema for OpenedEvents {
    // shortcut: every backend is a database so far. The first backend with an error of its
    // own makes this an enum of the two.
    type Error = DbErr;

    fn name(&self) -> &str {
        match self {
            OpenedEvents::Db(db) => db.schema.name(),
        }
    }

    fn min(&self) -> u64 {
        match self {
            OpenedEvents::Db(db) => db.schema.min(),
        }
    }

    fn newest(&self) -> u64 {
        match self {
            OpenedEvents::Db(db) => db.schema.newest(),
        }
    }

    async fn found(&mut self) -> Result<u64, DbErr> {
        match self {
            OpenedEvents::Db(db) => db.schema.found().await,
        }
    }

    async fn apply(&mut self) -> Result<(), DbErr> {
        match self {
            OpenedEvents::Db(db) => db.schema.apply().await,
        }
    }

    async fn undo(&mut self) -> Result<Option<String>, DbErr> {
        match self {
            OpenedEvents::Db(db) => db.schema.undo().await,
        }
    }
}

pub struct State {
    config: Config,
    db: DatabaseConnection,
    events: Events,
    schema: AtomicU64,
    http: reqwest::Client,
    timing: Timing,
}

impl State {
    /// `schema` is the version the primary database is at.
    pub fn new(
        config: Config,
        outgoing: &Outgoing,
        db: DatabaseConnection,
        events: Events,
        schema: u64,
        timing: Timing,
    ) -> anyhow::Result<Arc<Self>> {
        // A token request that follows a redirect could carry the client secret elsewhere.
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
        let mut roots = Vec::new();

        for pem in &outgoing.tls.roots {
            let pem = pem.read().context("reading the CA roots")?;
            roots.extend(reqwest::Certificate::from_pem_bundle(pem.as_bytes())?);
        }

        let http = if outgoing.tls.system_roots {
            http.tls_certs_merge(roots)
        } else {
            http.tls_certs_only(roots)
        };

        Ok(Arc::new(State {
            config,
            db,
            events,
            timing,
            schema: AtomicU64::new(schema),
            http: http.build()?,
        }))
    }

    /// The schema the primary database is at. Code that needs what a migration added asks
    /// this first, and takes the older way while the database is not there yet.
    pub fn schema(&self) -> u64 {
        self.schema.load(Ordering::Relaxed)
    }

    pub fn set_schema(&self, schema: u64) {
        self.schema.store(schema, Ordering::Relaxed);
    }
}

/// GitHub sends no payload above 25 MB.
const WEBHOOK_LIMIT: usize = 25 * 1024 * 1024;

pub fn router(state: Arc<State>) -> Router {
    Router::new()
        .route("/api", any(api::connect))
        .route("/auth/github", get(auth::start))
        .route("/auth/github/callback", get(auth::callback))
        .route(
            "/forge/github/webhook",
            post(webhook::webhook).layer(DefaultBodyLimit::max(WEBHOOK_LIMIT)),
        )
        .with_state(state)
}

/// Does the work the queues hold, and never returns. Every copy of the server runs this.
pub async fn work(state: Arc<State>) {
    ingest::work(&state).await;
}
