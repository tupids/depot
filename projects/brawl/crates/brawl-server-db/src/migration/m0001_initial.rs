use sea_orm::DbBackend;
use sea_orm_migration::prelude::*;
use sea_orm_migration::schema::*;

/// A column that holds a time. MySQL keeps whole seconds unless the type asks for more, and
/// it rounds, so a time read back could be half a second ahead of the one written.
fn time(manager: &SchemaManager, name: &'static str) -> ColumnDef {
    let mut column = ColumnDef::new(name);
    if manager.get_database_backend() == DbBackend::MySql {
        column.custom("timestamp(6)");
    } else {
        column.timestamp_with_time_zone();
    }

    column
}

#[derive(DeriveMigrationName)]
pub(super) struct Migration;

const TABLES: [&str; 8] = [
    "repositories",
    "branches",
    "tags",
    "pull_requests",
    "deliveries",
    "users",
    "sessions",
    "access",
];

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table("repositories")
                    .col(uuid("id").primary_key())
                    .col(big_integer_uniq("github_id"))
                    .col(big_integer("installation_id"))
                    .col(string("name"))
                    .col(boolean("private"))
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("repositories_installation_id")
                    .table("repositories")
                    .col("installation_id")
                    .to_owned(),
            )
            .await?;

        for table in ["branches", "tags"] {
            manager
                .create_table(
                    Table::create()
                        .table(table)
                        .col(uuid("repository_id"))
                        .col(string("name"))
                        .col(string("sha"))
                        .primary_key(Index::create().col("repository_id").col("name"))
                        .to_owned(),
                )
                .await?;
        }

        manager
            .create_table(
                Table::create()
                    .table("pull_requests")
                    .col(uuid("repository_id"))
                    .col(big_integer("number"))
                    .col(string("title"))
                    .col(string("state"))
                    .col(string("base_branch"))
                    .col(string("base_sha"))
                    .col(string("head_branch"))
                    .col(string("head_sha"))
                    .col(string_null("merge_sha"))
                    .primary_key(Index::create().col("repository_id").col("number"))
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table("deliveries")
                    .col(string("id").primary_key())
                    .col(string("kind"))
                    .col(text_null("payload"))
                    .col(text_null("unpublished"))
                    .col(time(manager, "received_at").not_null().take())
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table("users")
                    .col(uuid("id").primary_key())
                    .col(big_integer_uniq("github_id"))
                    .col(string("login"))
                    .col(string("avatar_url"))
                    .col(time(manager, "access_checked_at").null().take())
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table("sessions")
                    .col(string("token_hash").primary_key())
                    .col(uuid("user_id"))
                    .col(text("forge_token"))
                    .col(text_null("forge_refresh_token"))
                    .col(time(manager, "expires_at").not_null().take())
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("sessions_user_id")
                    .table("sessions")
                    .col("user_id")
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table("access")
                    .col(uuid("user_id"))
                    .col(uuid("repository_id"))
                    .col(string("permission"))
                    .primary_key(Index::create().col("user_id").col("repository_id"))
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in TABLES {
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
