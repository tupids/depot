use brawl_server_api::{Error, Repositories};
use brawl_server_db::entity::delivery;
use hmac::{Hmac, KeyInit, Mac};
use sea_orm::EntityTrait;
use serde_json::{Value, json};
use sha2::Sha256;

use crate::common::*;

on_databases!(a_webhook_is_taken_only_with_the_right_signature);
async fn a_webhook_is_taken_only_with_the_right_signature(brawl: Brawl) {
    let body = push("main", Some("a"));

    assert_eq!(brawl.post("push", "1", &body, "sha256=00").await, 401);
    assert_eq!(brawl.post("push", "1", &body, "nonsense").await, 401);

    // The signature of another body does not sign this one.
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(b"another body");
    let other = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
    assert_eq!(brawl.post("push", "1", &body, &other).await, 401);

    brawl.settled().await;
    let anonymous = brawl.connect(None).await;
    assert!(
        anonymous
            .repositories
            .list()
            .await
            .unwrap()
            .state
            .is_empty()
    );

    assert_eq!(brawl.deliver("push", "1", &body).await, 202);

    // An event brawl keeps nothing of is answered and dropped.
    assert_eq!(brawl.deliver("ping", "2", "{}").await, 200);
}

on_databases!(deliveries_become_what_the_panel_reads);
async fn deliveries_become_what_the_panel_reads(brawl: Brawl) {
    let api = brawl.connect(None).await;

    // A push of a tag, and of a branch in the same repository.
    brawl.apply("push", "1", PUSH).await;
    brawl.apply("push", "2", &push("main", Some("abc"))).await;
    let id = id_of(&api, "gagbo/app-test-repo").await;
    let state = api.repositories.get(id).await.unwrap().state;
    assert_eq!(state.tags.len(), 1);
    assert_eq!(state.tags[0].name, "v0.2.1");
    assert_eq!(
        state.tags[0].sha,
        "f19c884ab35c8d243bf9d857d631a5d4f190079f"
    );
    assert_eq!(state.branches.len(), 1);
    assert_eq!(state.branches[0].sha, "abc");

    brawl.apply("push", "3", &push("main", None)).await;
    let state = api.repositories.get(id).await.unwrap().state;
    assert!(state.branches.is_empty());

    // A pull request that is opened and then closed.
    brawl.apply("pull_request", "4", PULL_REQUEST_OPENED).await;
    let id = id_of(&api, "gagbo/ouro-closures").await;
    let state = api.repositories.get(id).await.unwrap().state;
    assert_eq!(state.pull_requests.len(), 1);
    assert_eq!(state.pull_requests[0].number, 2);
    assert_eq!(state.pull_requests[0].head.branch, "test_pr");
    assert_eq!(
        state.pull_requests[0].state,
        brawl_server_api::PullRequestState::Open
    );

    brawl.apply("pull_request", "5", PULL_REQUEST_CLOSED).await;
    let state = api.repositories.get(id).await.unwrap().state;
    assert_eq!(
        state.pull_requests[0].state,
        brawl_server_api::PullRequestState::Closed
    );

    // An installation brings its repositories, and takes them with it. An anonymous
    // caller sees the two public ones.
    brawl.apply("installation", "6", INSTALLATION_CREATED).await;
    let list = api.repositories.list().await.unwrap().state;
    assert!(named(&list, "gagbo/octocrab").is_some());
    assert!(named(&list, "gagbo/ViscoElRebound").is_some());
    assert!(named(&list, "gagbo/Sizr").is_none());
    assert_eq!(list.len(), 4);

    brawl.apply("installation", "7", INSTALLATION_DELETED).await;
    let list = api.repositories.list().await.unwrap().state;
    assert_eq!(list.len(), 2);

    // A repository that is renamed keeps its id and its pull requests.
    let mut renamed: Value = serde_json::from_str(REPOSITORY_DELETED).unwrap();
    renamed["action"] = json!("renamed");
    renamed["repository"] =
        serde_json::from_str::<Value>(PULL_REQUEST_OPENED).unwrap()["repository"].clone();
    renamed["repository"]["full_name"] = json!("gagbo/renamed");
    brawl.apply("repository", "8", &renamed.to_string()).await;
    assert_eq!(id_of(&api, "gagbo/renamed").await, id);

    // A repository that is deleted, or taken out of the installation, is gone.
    let mut deleted = renamed.clone();
    deleted["action"] = json!("deleted");
    brawl.apply("repository", "9", &deleted.to_string()).await;
    let list = api.repositories.list().await.unwrap().state;
    assert!(named(&list, "gagbo/renamed").is_none());
    assert!(matches!(
        api.repositories.get(id).await,
        Err(Error::NotFound)
    ));

    brawl
        .apply("installation_repositories", "10", REPOSITORIES_REMOVED)
        .await;
    assert_eq!(api.repositories.list().await.unwrap().state.len(), 1);
}

on_databases!(a_delivery_sent_again_is_applied_once);
async fn a_delivery_sent_again_is_applied_once(brawl: Brawl) {
    let api = brawl.connect(None).await;
    brawl.apply("push", "1", &push("main", Some("old"))).await;
    brawl.apply("push", "2", &push("main", Some("new"))).await;

    // GitHub sends the first one again. Applied twice, it would move the branch back.
    brawl.apply("push", "1", &push("main", Some("old"))).await;

    let id = id_of(&api, "gagbo/app-test-repo").await;
    let state = api.repositories.get(id).await.unwrap().state;
    assert_eq!(state.branches[0].sha, "new");
}

on_databases!(a_delivery_that_cannot_be_read_is_kept);
async fn a_delivery_that_cannot_be_read_is_kept(brawl: Brawl) {
    brawl.apply("push", "1", r#"{"ref": 5}"#).await;

    let delivery = |id: &'static str| {
        let db = brawl.db.clone();
        async move {
            let found = delivery::Entity::find_by_id(id).one(&db).await;

            found.unwrap().unwrap()
        }
    };
    let kept = delivery("1").await;
    assert_eq!(kept.payload.as_deref(), Some(r#"{"ref": 5}"#));

    // A delivery that was read keeps no payload.
    brawl.apply("push", "2", PUSH).await;
    let read = delivery("2").await;
    assert_eq!(read.payload, None);
    assert_eq!(read.unpublished, None);
}
