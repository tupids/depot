//! The migrations of the events tables, in the order they apply.

mod m0001_initial;

use sea_orm_migration::prelude::*;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(m0001_initial::Migration)]
    }

    // The events tables can be in the primary database, which has a table of its own for
    // the migrations applied to it.
    fn migration_table_name() -> DynIden {
        "brawl_events_migrations".into_iden()
    }
}
