use sea_orm_migration::prelude::*;
use sea_orm_migration::schema::*;

#[derive(DeriveMigrationName)]
pub(super) struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table("events")
                    .col(big_integer("seq").primary_key())
                    .col(string("topic"))
                    .col(blob("message"))
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table("event_jobs")
                    .col(string("queue"))
                    .col(big_integer("seq"))
                    .col(blob("job"))
                    .col(big_integer("visible_at"))
                    .col(big_integer("tries"))
                    .primary_key(Index::create().col("queue").col("seq"))
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table("event_dead_jobs")
                    .col(string("queue"))
                    .col(big_integer("seq"))
                    .col(blob("job"))
                    .primary_key(Index::create().col("queue").col("seq"))
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table("event_counters")
                    .col(string("name").primary_key())
                    .col(big_integer("value"))
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // The counters go first because a publish and a claim lock them before the other
        // tables. Any other order can deadlock with a server that is still running.
        for table in ["event_counters", "event_jobs", "event_dead_jobs", "events"] {
            manager
                .drop_table(Table::drop().table(table).to_owned())
                .await?;
        }

        Ok(())
    }

    // SQLite gets no transaction around a migration otherwise, and one that fails halfway
    // would leave some of its tables behind.
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }
}
