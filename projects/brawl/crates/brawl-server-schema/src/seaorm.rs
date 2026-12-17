//! Schema versions of a database reached through SeaORM.
//!
//! The migrations of a crate are a [`MigratorTrait`], and the version of a database is the
//! number of them it has applied. Each crate names its own table of applied migrations, so
//! two crates can share a database or have one each.

use std::marker::PhantomData;

use sea_orm::sea_query::{Asterisk, Expr, Query};
use sea_orm::{ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbErr, ExprTrait};
use sea_orm_migration::MigratorTrait;

use crate::Schema;

/// Connects to the database `url` names. Its scheme picks the backend.
pub async fn connect(url: &str) -> Result<DatabaseConnection, DbErr> {
    let mut options = ConnectOptions::new(url);

    // Every statement would be logged at the level `info` otherwise.
    options.sqlx_logging(false);

    Database::connect(options).await
}

pub struct SeaOrmSchema<M> {
    name: String,
    db: DatabaseConnection,
    min: u64,
    migrator: PhantomData<fn() -> M>,
}

impl<M> SeaOrmSchema<M> {
    /// `name` is the database as an error names it, as in `the primary database`. `min` is
    /// the oldest version the code of this build still runs against.
    pub fn new(name: &str, db: DatabaseConnection, min: u64) -> Self {
        SeaOrmSchema {
            name: name.to_owned(),
            db,
            min,
            migrator: PhantomData,
        }
    }
}

impl<M: MigratorTrait> Schema for SeaOrmSchema<M> {
    type Error = DbErr;

    fn name(&self) -> &str {
        &self.name
    }

    fn min(&self) -> u64 {
        self.min
    }

    fn newest(&self) -> u64 {
        M::migrations().len() as u64
    }

    async fn found(&mut self) -> Result<u64, DbErr> {
        // The migrator's own list fails on a migration this build does not have, and a
        // server has to tell a database that a newer build migrated from a broken one.
        let count = Query::select()
            .expr(Expr::col(Asterisk).count())
            .from(M::migration_table_name())
            .to_owned();
        let row = self.db.query_one(&count).await?;
        let found: i64 = match row {
            Some(row) => row.try_get_by_index(0)?,
            None => 0,
        };

        Ok(found as u64)
    }

    async fn apply(&mut self) -> Result<(), DbErr> {
        M::up(&self.db, None).await
    }

    async fn undo(&mut self) -> Result<Option<String>, DbErr> {
        let applied = M::get_applied_migrations(&self.db).await?;
        let Some(newest) = applied.last() else {
            return Ok(None);
        };

        let name = newest.name().to_owned();
        tracing::warn!(
            database = self.name,
            name,
            "undoing a migration, which deletes everything the migration added"
        );
        M::down(&self.db, Some(1)).await?;

        Ok(Some(name))
    }
}
