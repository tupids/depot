//! The primary database of the brawl server.

pub mod entity;
mod migration;

pub use brawl_server_schema::seaorm::connect;
pub use migration::Migrator;
pub use sea_orm::DatabaseConnection;

use brawl_server_schema::seaorm::SeaOrmSchema;

/// The oldest schema version the code of this build still runs against. Raise it in the
/// release after the one that stopped using what an older version had.
const MIN_SCHEMA: u64 = 1;

/// The schema of `db`. `name` is the database as an error names it.
pub fn schema(name: &str, db: DatabaseConnection) -> SeaOrmSchema<Migrator> {
    SeaOrmSchema::new(name, db, MIN_SCHEMA)
}
