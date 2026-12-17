//! The version of the schema a store is at, and whether this build can run against it.
//!
//! A store is anything the brawl server keeps data in that has a layout to migrate: a
//! database, a ClickHouse table set, the streams of a message queue. Each one implements
//! [`Schema`], and the rules here are the same for all of them.
//!
//! Migrations are applied by [`migrate`] only, never by a server on start. A server can run
//! against every version from the oldest it supports to the newest it was built with, so a
//! release is deployed everywhere first and the store is migrated after.

#[cfg(feature = "seaorm")]
pub mod seaorm;

use std::future::Future;
use std::time::Duration;

/// The schema of one store, as this build knows it. The version of a store is the number of
/// migrations applied to it.
pub trait Schema {
    type Error: std::error::Error + Send + Sync + 'static;

    /// The store as an error names it, as in `the primary database`.
    fn name(&self) -> &str;

    /// The oldest version the code of this build still runs against. Raise it in the release
    /// after the one that stopped using what an older version had.
    fn min(&self) -> u64;

    /// The newest version this build knows.
    fn newest(&self) -> u64;

    /// The version the store is at, which is 0 for one that was migrated to nothing yet.
    fn found(&mut self) -> impl Future<Output = Result<u64, Self::Error>> + Send;

    /// Applies the migrations the store does not have yet, and records each one in it.
    fn apply(&mut self) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Takes the newest applied migration back out of the store, by what the store recorded
    /// for that when it applied it. Everything the migration added is deleted. Gives the name
    /// of the migration, or `None` for a store with nothing applied.
    fn undo(&mut self) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send;
}

#[derive(Debug, thiserror::Error)]
pub enum Error<E: std::error::Error + 'static> {
    #[error("cannot read the schema version of {name}, run `brawl-server migrate` if it is new")]
    Unread {
        name: String,
        #[source]
        source: E,
    },

    #[error(
        "{name} is at schema {found}, and this build needs at least {min}: run `brawl-server migrate`"
    )]
    TooOld { name: String, found: u64, min: u64 },
    #[error(
        "{name} is at schema {found}, and this build knows up to {newest}: deploy a newer build"
    )]
    TooNew {
        name: String,
        found: u64,
        newest: u64,
    },

    #[error("cannot migrate {name}")]
    Store {
        name: String,
        #[source]
        source: E,
    },
}

/// Applies the migrations the store does not have yet, and returns the version it is at.
pub async fn migrate<S: Schema>(schema: &mut S) -> Result<u64, Error<S::Error>> {
    let name = schema.name().to_owned();
    let store = |source| Error::Store {
        name: name.clone(),
        source,
    };
    schema.apply().await.map_err(store)?;

    // A store that a newer build migrated is above what this build applies.
    schema.found().await.map_err(store)
}

/// The version the store is at, if this build can run against it.
pub async fn current<S: Schema>(schema: &mut S) -> Result<u64, Error<S::Error>> {
    let name = schema.name().to_owned();
    let found = match schema.found().await {
        Ok(found) => found,
        Err(source) => return Err(Error::Unread { name, source }),
    };
    let min = schema.min();
    let newest = schema.newest();

    if found < min {
        return Err(Error::TooOld { name, found, min });
    }

    if found > newest {
        return Err(Error::TooNew {
            name,
            found,
            newest,
        });
    }

    Ok(found)
}

/// Reads the version of the store every `every` and hands it to `seen`, so a server takes up
/// a migration without a restart. This returns once the store has left the range this build
/// can run against.
pub async fn follow<S: Schema>(
    mut schema: S,
    every: Duration,
    seen: impl Fn(u64),
) -> Error<S::Error> {
    let mut ticks = tokio::time::interval(every);
    loop {
        ticks.tick().await;
        match current(&mut schema).await {
            Ok(found) => seen(found),
            Err(error @ (Error::TooOld { .. } | Error::TooNew { .. })) => return error,
            // The store being away for a moment is no reason to stop serving.
            Err(error) => tracing::warn!(%error, "cannot read a schema version"),
        }
    }
}
