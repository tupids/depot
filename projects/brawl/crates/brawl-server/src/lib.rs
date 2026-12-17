//! The server of brawl.

mod api;
mod auth;
mod github;
mod ingest;
mod webhook;

use std::net::SocketAddr;
use std::path::Path;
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
use config::{Environment, File, FileFormat};
use sea_orm::DbErr;
use serde::Deserialize;

/// The waits of a running server. A test shortens them, and `default` is what `serve` uses.
#[derive(Clone, Debug)]
pub struct Timing {
    /// The time between two reads of new events from a database, which is how late a page
    /// can learn of a change.
    pub events_refresh: Duration,

    /// The age at which the repositories a user can reach are asked from GitHub again.
    /// Access that GitHub took away is gone here within this time.
    pub access_age: Duration,

    /// The time between two checks that the viewer of a watch may still see what it watches.
    pub recheck: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            events_refresh: Duration::from_secs(1),
            access_age: Duration::from_secs(5 * 60),
            recheck: Duration::from_secs(60),
        }
    }
}

/// The settings of the server: the TOML file `file`, if one is given, and over it the
/// environment variables that start with `BRAWL_`. A variable names a nested setting with
/// `__`, so `BRAWL_SERVICE__DB__URL` is `service.db.url`.
pub fn settings(file: Option<&Path>) -> Result<config::Config, config::ConfigError> {
    let mut settings = config::Config::builder();

    if let Some(file) = file {
        settings = settings.add_source(File::from(file).format(FileFormat::Toml));
    }

    settings.add_source(environment()).build()
}

fn environment() -> Environment {
    // Without `prefix_separator`, config-rs puts the `__` separator after the prefix too,
    // which makes the variables `BRAWL__LISTEN`.
    Environment::with_prefix("BRAWL")
        .prefix_separator("_")
        .separator("__")
}

/// Everything `serve` is set up with.
#[derive(Clone, Debug, Deserialize)]
pub struct Settings {
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,

    pub service: Services,

    #[serde(flatten)]
    pub config: Config,
}

fn default_listen() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 8080))
}

/// The services the server keeps its data in, which is the `service` table of the settings.
/// `serve` and `migrate` read the same settings, so a migration reaches exactly the services
/// the server runs against.
#[derive(Clone, Debug, Deserialize)]
pub struct Services {
    pub db: Database,

    #[serde(default)]
    pub events: EventsService,
}

/// The primary database.
#[derive(Clone, Debug, Deserialize)]
pub struct Database {
    /// As in `postgresql://brawl@localhost/brawl`.
    pub url: String,
}

/// The backend topics and queues are kept in, picked by `kind`.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventsService {
    /// A database. The primary database is used without `url`.
    Db { url: Option<String> },
}

impl Default for EventsService {
    fn default() -> Self {
        EventsService::Db { url: None }
    }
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
        let connection = brawl_server_db::connect(&self.db.url)
            .await
            .context("cannot connect to the primary database")?;
        let events = match &self.events {
            EventsService::Db { url } => {
                let connection = match url {
                    Some(url) if *url != self.db.url => brawl_server_events_db::connect(url)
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

#[derive(Clone, Debug, Deserialize)]
pub struct Config {
    /// The address people open the panel at, as in `https://brawl.example.com`. The server
    /// is reached under the same address.
    pub public_url: String,

    /// The webhook secret of the GitHub App.
    pub github_webhook_secret: String,

    /// The client id of the GitHub App.
    pub github_client_id: String,

    /// A client secret of the GitHub App.
    pub github_client_secret: String,

    /// The address of GitHub, for a GitHub Enterprise Server.
    #[serde(default = "default_github_url")]
    pub github_url: String,

    /// The address of the API of GitHub, for a GitHub Enterprise Server.
    #[serde(default = "default_github_api_url")]
    pub github_api_url: String,
}

fn default_github_url() -> String {
    "https://github.com".to_owned()
}

fn default_github_api_url() -> String {
    "https://api.github.com".to_owned()
}

pub struct State {
    config: Config,
    db: DatabaseConnection,
    events: Events,
    schema: AtomicU64,
    http: oauth2::reqwest::Client,
    timing: Timing,
}

impl State {
    /// `schema` is the version the primary database is at.
    pub fn new(
        config: Config,
        db: DatabaseConnection,
        events: Events,
        schema: u64,
        timing: Timing,
    ) -> Arc<Self> {
        Arc::new(State {
            config,
            db,
            events,
            timing,
            schema: AtomicU64::new(schema),
            // A token request that follows a redirect could carry the client secret elsewhere.
            http: oauth2::reqwest::Client::builder()
                .redirect(oauth2::reqwest::redirect::Policy::none())
                .build()
                .expect("the HTTP client has no settings that can fail"),
        })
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use config::{File, FileFormat};

    use super::*;

    #[test]
    fn the_settings_of_a_service_nest_under_its_name() {
        let file = File::from_str(
            r#"
            public_url = "https://brawl.example.com"
            github_webhook_secret = "secret"
            github_client_id = "id"
            github_client_secret = "client secret"

            [service.db]
            url = "postgresql://brawl@localhost/brawl"

            [service.events]
            kind = "db"
            "#,
            FileFormat::Toml,
        );
        let variables = HashMap::from([
            (
                "BRAWL_SERVICE__EVENTS__URL".to_owned(),
                "sqlite:events.db".to_owned(),
            ),
            ("BRAWL_LISTEN".to_owned(), "0.0.0.0:80".to_owned()),
        ]);
        let settings: Settings = config::Config::builder()
            .add_source(file)
            .add_source(environment().source(Some(variables)))
            .build()
            .unwrap()
            .try_deserialize()
            .unwrap();
        let EventsService::Db { url } = settings.service.events;

        assert_eq!(settings.listen, "0.0.0.0:80".parse().unwrap());
        assert_eq!(
            settings.service.db.url,
            "postgresql://brawl@localhost/brawl"
        );
        assert_eq!(url.as_deref(), Some("sqlite:events.db"));
        assert_eq!(settings.config.github_url, "https://github.com");

        // `migrate` reads the services alone, and events are in the primary database unless
        // they are set up.
        let variables = HashMap::from([(
            "BRAWL_SERVICE__DB__URL".to_owned(),
            "sqlite::memory:".to_owned(),
        )]);
        let services: Services = config::Config::builder()
            .add_source(environment().source(Some(variables)))
            .build()
            .unwrap()
            .get("service")
            .unwrap();
        let EventsService::Db { url } = services.events;

        assert_eq!(services.db.url, "sqlite::memory:");
        assert_eq!(url, None);
    }
}
