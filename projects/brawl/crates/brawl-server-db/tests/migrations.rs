use brawl_server_schema::{Error, Schema, current, migrate};
use sea_orm::ActiveValue::Set;
use sea_orm::prelude::Uuid;
use sea_orm::{ConnectionTrait, EntityTrait};

use brawl_server_db::entity::{PullRequestState, pull_request, repository};

#[tokio::test]
async fn migrations_make_the_tables_the_entities_read() {
    let db = brawl_server_db::connect("sqlite::memory:").await.unwrap();
    let mut schema = brawl_server_db::schema("the test database", db.clone());
    assert!(matches!(
        current(&mut schema).await,
        Err(Error::Unread { .. })
    ));

    let version = migrate(&mut schema).await.unwrap();
    assert_eq!(version, schema.newest());
    assert_eq!(current(&mut schema).await.unwrap(), version);
    assert_eq!(migrate(&mut schema).await.unwrap(), version);

    let id = Uuid::now_v7();
    let stored = repository::ActiveModel {
        id: Set(id),
        github_id: Set(7),
        installation_id: Set(1),
        name: Set("acme/website".to_owned()),
        private: Set(true),
    };
    repository::Entity::insert(stored).exec(&db).await.unwrap();

    let opened = pull_request::ActiveModel {
        repository_id: Set(id),
        number: Set(3),
        title: Set("Add a page".to_owned()),
        state: Set(PullRequestState::Open),
        base_branch: Set("main".to_owned()),
        base_sha: Set("a".to_owned()),
        head_branch: Set("page".to_owned()),
        head_sha: Set("b".to_owned()),
        merge_sha: Set(None),
    };
    pull_request::Entity::insert(opened)
        .exec(&db)
        .await
        .unwrap();

    let read = pull_request::Entity::find_by_id((id, 3))
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read.state, PullRequestState::Open);
    assert_eq!(read.merge_sha, None);
}

#[tokio::test]
async fn a_schema_outside_what_the_build_knows_is_refused() {
    let db = brawl_server_db::connect("sqlite::memory:").await.unwrap();
    let mut schema = brawl_server_db::schema("the test database", db.clone());
    migrate(&mut schema).await.unwrap();

    // A newer build has applied one more.
    db.execute_unprepared(
        "INSERT INTO brawl_migrations (version, applied_at) VALUES ('m9999_later', 0)",
    )
    .await
    .unwrap();
    assert!(matches!(
        current(&mut schema).await,
        Err(Error::TooNew { .. })
    ));

    // An older build has no way to know what the newer migration needs, so it applies
    // nothing.
    assert!(matches!(
        migrate(&mut schema).await,
        Err(Error::Store { .. })
    ));

    db.execute_unprepared("DELETE FROM brawl_migrations")
        .await
        .unwrap();
    assert!(matches!(
        current(&mut schema).await,
        Err(Error::TooOld { .. })
    ));
}
