use brawl_server_api::Repositories;
use futures::future;
use serde_json::Value;

use crate::common::*;

on_databases!(a_watch_follows_what_changes_after_it_began);
async fn a_watch_follows_what_changes_after_it_began(brawl: Brawl) {
    let api = brawl.connect(None).await;
    let mut list = api.repositories.list().await.unwrap();
    assert!(list.state.is_empty());

    brawl.apply("push", "1", &push("main", Some("first"))).await;
    until(&mut list, |list| list.len() == 1).await;
    let id = list.state[0].id;

    let mut watch = api.repositories.get(id).await.unwrap();
    assert_eq!(watch.state.branches[0].sha, "first");

    // Ten pushes at once, each to a branch of its own, all arrive.
    let pushes = (0..10).map(|n| {
        let brawl = &brawl;
        async move {
            let body = push(&format!("branch-{n}"), Some("sha"));
            assert_eq!(brawl.deliver("push", &format!("p{n}"), &body).await, 202);
        }
    });
    future::join_all(pushes).await;
    until(&mut watch, |state| state.branches.len() == 11).await;

    brawl
        .apply("push", "2", &push("main", Some("second")))
        .await;
    until(&mut watch, |state| {
        state.branches.iter().any(|branch| branch.sha == "second")
    })
    .await;

    brawl.apply("push", "3", &push("main", None)).await;
    until(&mut watch, |state| state.branches.len() == 10).await;

    brawl.apply("push", "4", PUSH).await;
    until(&mut watch, |state| state.tags.len() == 1).await;

    // Removing the repository ends its watch, and takes it off the list.
    let mut deleted: Value = serde_json::from_str(REPOSITORY_DELETED).unwrap();
    deleted["repository"] = serde_json::from_str::<Value>(PUSH).unwrap()["repository"].clone();
    brawl.apply("repository", "5", &deleted.to_string()).await;
    ended(&mut watch).await;
    until(&mut list, |list| list.is_empty()).await;
}

// Two copies need a database both can open, and an in-memory SQLite is one each.
on_databases!(a_change_taken_by_one_copy_reaches_a_watch_on_another: postgresql, mysql);
async fn a_change_taken_by_one_copy_reaches_a_watch_on_another(brawl: Brawl) {
    let other = connect(brawl.another_copy().await, None).await;
    let mut list = other.repositories.list().await.unwrap();

    brawl.apply("push", "1", &push("main", Some("a"))).await;
    until(&mut list, |list| list.len() == 1).await;

    let mut watch = other.repositories.get(list.state[0].id).await.unwrap();
    brawl.apply("push", "2", &push("main", Some("b"))).await;
    until(&mut watch, |state| state.branches[0].sha == "b").await;
}
