use std::time::Duration;

use brawl_server::{Config, Flags, Services, Settings, State, Timing, router, serve, work};
use brawl_server_schema::{Schema, current, follow, migrate};
use clap::{Parser, Subcommand, ValueEnum};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

/// The time between two reads of a schema version, which is how long a server takes to
/// notice a migration.
const SCHEMA_REFRESH: Duration = Duration::from_secs(5);

#[derive(Parser)]
#[command(
    name = "brawl-server",
    version,
    about = "The server behind brawl's panel"
)]
struct Cli {
    #[command(flatten)]
    flags: Flags,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serves the panel's API and takes the webhooks of GitHub. This never changes a schema.
    Serve,

    /// Applies the migrations the services do not have yet. Run this once every server runs
    /// a build that knows the new schema.
    Migrate {
        /// Takes the newest migration of one service back out instead, and applies nothing.
        /// Everything that migration added to the database is deleted.
        #[arg(long, value_name = "SERVICE")]
        undo: Option<Service>,
    },
}

/// A service with a schema, by its name under `service` in the settings.
#[derive(Clone, Copy, ValueEnum)]
enum Service {
    Db,
    Events,
}

async fn undo_newest<S: Schema>(schema: &mut S) -> anyhow::Result<()> {
    match schema.undo().await? {
        Some(name) => println!("undid {name} of {}", schema.name()),
        None => println!("{} has no migration to undo", schema.name()),
    }

    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // SeaORM turns on the `env-filter` feature, with which the plain `fmt::init` shows only
    // errors unless `RUST_LOG` is set.
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let cli = Cli::parse();

    match cli.command {
        Command::Migrate { undo } => {
            let services = Services::read(&cli.flags)?;
            let mut opened = services.open().await?;

            if let Some(service) = undo {
                return match service {
                    Service::Db => undo_newest(&mut opened.db.schema).await,
                    Service::Events => undo_newest(&mut opened.events).await,
                };
            }

            let version = migrate(&mut opened.db.schema).await?;
            println!("the primary database is at schema {version}");
            let version = migrate(&mut opened.events).await?;
            println!("the events database is at schema {version}");

            Ok(())
        }
        Command::Serve => {
            let Settings {
                api,
                outgoing,
                service,
                public_url,
                forge,
            } = Settings::read(&cli.flags)?;
            let config = Config {
                public_url,
                allowed_origins: api.allowed_origins.clone(),
                forge,
            };
            let mut opened = service.open().await?;
            let version = current(&mut opened.db.schema).await?;
            current(&mut opened.events).await?;

            let timing = Timing::default();
            let events = opened.events.start(&timing).await?;
            let db = opened.db.connection;
            let state = State::new(config, &outgoing, db, events, version, timing)?;
            let listener = TcpListener::bind(api.listen).await?;
            tracing::info!(listen = %api.listen, tls = api.tls.is_some(), schema = version, "serving");

            tokio::select! {
                served = serve(listener, &api, router(state.clone())) => served,
                () = work(state.clone()) => Ok(()),
                _ = tokio::signal::ctrl_c() => Ok(()),
                error = follow(opened.db.schema, SCHEMA_REFRESH, |version| state.set_schema(version)) => {
                    Err(error.into())
                }
                error = follow(opened.events, SCHEMA_REFRESH, |_| ()) => Err(error.into()),
            }
        }
    }
}
