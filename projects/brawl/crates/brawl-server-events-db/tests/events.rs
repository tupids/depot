use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::bail;
use brawl_server_events::{Events, Queue, Topic};
use futures::StreamExt;
use sea_orm::{DatabaseConnection, EntityTrait};
use tokio::sync::mpsc;

use brawl_server_events_db::entity::{dead_job, job};
use brawl_server_events_db::{DbEvents, MAX_TRIES};

struct Room(&'static str);

impl Topic for Room {
    type Message = String;

    fn name(&self) -> String {
        format!("room:{}", self.0)
    }
}

struct Letters;

impl Queue for Letters {
    type Job = String;

    const NAME: &'static str = "letters";
}

async fn events() -> Events {
    events_in().await.0
}

async fn events_in() -> (Events, DatabaseConnection) {
    let db = brawl_server_events_db::connect("sqlite::memory:")
        .await
        .unwrap();
    let mut schema = brawl_server_events_db::schema("the test database", db.clone());
    let version = brawl_server_schema::migrate(&mut schema).await.unwrap();
    assert_eq!(
        brawl_server_schema::current(&mut schema).await.unwrap(),
        version
    );

    let backend = DbEvents::start(db.clone(), Duration::from_millis(10))
        .await
        .unwrap();

    (Events::new(backend), db)
}

#[tokio::test]
async fn a_message_reaches_the_subscribers_of_its_topic_in_order() {
    let events = events().await;
    let mut kitchen = events.subscribe(&Room("kitchen"));
    let mut also_kitchen = events.subscribe(&Room("kitchen"));
    let mut hall = events.subscribe(&Room("hall"));

    events
        .publish(&Room("kitchen"), &"first".into())
        .await
        .unwrap();
    events
        .publish(&Room("hall"), &"theirs".into())
        .await
        .unwrap();
    events
        .publish(&Room("kitchen"), &"second".into())
        .await
        .unwrap();

    assert_eq!(kitchen.next().await.unwrap(), "first");
    assert_eq!(kitchen.next().await.unwrap(), "second");
    assert_eq!(also_kitchen.next().await.unwrap(), "first");
    assert_eq!(hall.next().await.unwrap(), "theirs");
}

#[tokio::test]
async fn a_job_goes_to_one_worker_and_comes_back_until_it_is_done() {
    let events = events().await;
    let lease = Duration::from_millis(50);
    let (done_tx, mut done_rx) = mpsc::unbounded_channel();
    let tries = Arc::new(AtomicUsize::new(0));

    // Two workers stand for two copies of the server.
    for worker in 0..2 {
        let events = events.clone();
        let done = done_tx.clone();
        let tries = tries.clone();
        tokio::spawn(async move {
            events
                .work(Letters, lease, |letter: String| {
                    let done = done.clone();
                    let tries = tries.clone();
                    async move {
                        // The first try of this one fails, as a server stopping would.
                        if letter == "retried" && tries.fetch_add(1, Ordering::SeqCst) == 0 {
                            bail!("stopped in the middle");
                        }

                        done.send((worker, letter)).unwrap();

                        Ok(())
                    }
                })
                .await;
        });
    }

    for letter in ["a", "b", "retried", "c"] {
        events.enqueue(Letters, &letter.into()).await.unwrap();
    }

    let mut done = Vec::new();
    for _ in 0..4 {
        done.push(done_rx.recv().await.unwrap().1);
    }

    done.sort();
    assert_eq!(done, ["a", "b", "c", "retried"]);
    assert_eq!(tries.load(Ordering::SeqCst), 2);

    // Every job was finished, so none comes back after its lease.
    tokio::time::sleep(lease * 3).await;
    assert!(done_rx.try_recv().is_err());
}

#[tokio::test]
async fn a_job_that_is_never_finished_goes_to_the_dead_letter_queue() {
    let (events, db) = events_in().await;
    let tries = Arc::new(AtomicUsize::new(0));
    let (done_tx, mut done_rx) = mpsc::unbounded_channel();

    tokio::spawn({
        let events = events.clone();
        let tries = tries.clone();
        async move {
            events
                .work(Letters, Duration::from_millis(20), |letter: String| {
                    let tries = tries.clone();
                    let done = done_tx.clone();
                    async move {
                        if letter == "poison" {
                            tries.fetch_add(1, Ordering::SeqCst);
                            bail!("cannot be done");
                        }

                        done.send(letter).unwrap();

                        Ok(())
                    }
                })
                .await;
        }
    });

    events.enqueue(Letters, &"poison".into()).await.unwrap();
    events.enqueue(Letters, &"fine".into()).await.unwrap();

    // The job behind the failing one is not held up by it.
    assert_eq!(done_rx.recv().await.unwrap(), "fine");

    let dead = loop {
        if let Some(dead) = dead_job::Entity::find().one(&db).await.unwrap() {
            break dead;
        }

        tokio::time::sleep(Duration::from_millis(10)).await;
    };

    assert_eq!(dead.queue, "letters");
    assert_eq!(dead.job, b"\"poison\"");
    assert_eq!(tries.load(Ordering::SeqCst) as i64, MAX_TRIES);
    assert!(job::Entity::find().one(&db).await.unwrap().is_none());
}
