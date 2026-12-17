//! The migrations of the primary database, in the order they apply.
//!
//! A migration is written by hand and says the tables themselves. It does not use the
//! entities, which change with the code while an applied migration has to stay what it was.

mod m0001_initial;

use sea_orm_migration::prelude::*;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(m0001_initial::Migration)]
    }

    fn migration_table_name() -> DynIden {
        "brawl_migrations".into_iden()
    }
}
