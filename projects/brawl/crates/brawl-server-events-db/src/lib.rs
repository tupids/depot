//! The topics and queues of the brawl server kept in a database reached through SeaORM,
//! which every copy of the server reads about once a second. The database can be the
//! primary one or one of its own.

pub mod entity;
mod migration;

pub use brawl_server_schema::seaorm::connect;
pub use migration::Migrator;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use brawl_server_events::{Backend, Claimed};
use brawl_server_schema::seaorm::SeaOrmSchema;
use futures::stream::BoxStream;
use sea_orm::sea_query::{Expr, OnConflict};
use sea_orm::{
    ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait,
    ExprTrait, QueryFilter, QueryOrder, QuerySelect, TransactionTrait,
};
use tokio::sync::{Notify, broadcast};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::entity::{counter, dead_job, event, job};

/// The counter that numbers the events.
const EVENTS: &str = "events";

/// The oldest schema version the code of this build still runs against. Raise it in the
/// release after the one that stopped using what an older version had.
const MIN_SCHEMA: u64 = 1;

/// The schema of `db`. `name` is the database as an error names it.
pub fn schema(name: &str, db: DatabaseConnection) -> SeaOrmSchema<Migrator> {
    SeaOrmSchema::new(name, db, MIN_SCHEMA)
}

/// The times a job is handed out before it goes to the dead letter queue. A job comes back
/// once per lease, so five tries outlast a short outage of what the job needs, and a job
/// that can never succeed stops costing a try per lease.
pub const MAX_TRIES: i64 = 5;

/// The messages one subscriber may be behind by before its stream ends.
const BEHIND: usize = 1024;

type Topics = Arc<Mutex<HashMap<String, broadcast::Sender<Vec<u8>>>>>;

pub struct DbEvents {
    db: DatabaseConnection,
    every: Duration,
    topics: Topics,

    /// Wakes the workers of this copy when it enqueues a job, so they need not wait for
    /// their next look at the table.
    enqueued: Notify,
}

/// Takes the next number of the counter `name`, which locks its row until `db` commits.
async fn next(db: &impl ConnectionTrait, name: String) -> Result<i64, DbErr> {
    let first = counter::ActiveModel {
        name: Set(name),
        value: Set(1),
    };
    let add_one = OnConflict::column(counter::Column::Name)
        .value(
            counter::Column::Value,
            Expr::col((counter::Entity, counter::Column::Value)).add(1),
        )
        .to_owned();
    let counter = counter::Entity::insert(first)
        .on_conflict(add_one)
        .exec_with_returning(db)
        .await?;

    Ok(counter.value)
}

fn now() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is set after 1970");

    since.as_millis() as i64
}

impl DbEvents {
    /// Starts reading the events published after this call, every `every`.
    // shortcut: this reads the table while nobody is subscribed too, and never deletes an
    // event. Pause it without subscribers if the idle query keeps a database awake, and
    // delete events older than a few minutes once the table is worth pruning.
    pub async fn start(db: DatabaseConnection, every: Duration) -> Result<Self, DbErr> {
        let mut seq = counter::Entity::find_by_id(EVENTS)
            .one(&db)
            .await?
            .map_or(0, |counter| counter.value);
        let topics = Topics::default();
        let events = DbEvents {
            db: db.clone(),
            every,
            topics: topics.clone(),
            enqueued: Notify::new(),
        };

        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(every);
            loop {
                ticks.tick().await;
                let read = event::Entity::find()
                    .filter(event::Column::Seq.gt(seq))
                    .order_by_asc(event::Column::Seq)
                    .limit(BEHIND as u64)
                    .all(&db)
                    .await;
                let events = match read {
                    Ok(events) => events,
                    Err(error) => {
                        tracing::warn!(%error, "cannot read new events");

                        continue;
                    }
                };

                let mut topics = topics.lock().unwrap();
                for event in events {
                    seq = event.seq;
                    let Some(subscribers) = topics.get(&event.topic) else {
                        continue;
                    };

                    // A send fails once every subscriber of the topic is gone.
                    if subscribers.send(event.message).is_err() {
                        topics.remove(&event.topic);
                    }
                }
            }
        });

        Ok(events)
    }

    /// Takes the oldest job of `queue` a worker may take now, if there is one.
    async fn take(&self, queue: &str, lease: Duration) -> Result<Option<Claimed>, DbErr> {
        let transaction = self.db.begin().await?;

        // This takes the lock on the counter of the queue. Without it two workers could
        // read the same job as free before either has marked it as taken.
        next(&transaction, format!("queue:{queue}")).await?;

        let now = now();
        let found = loop {
            let found = job::Entity::find()
                .filter(job::Column::Queue.eq(queue))
                .filter(job::Column::VisibleAt.lte(now))
                .order_by_asc(job::Column::Seq)
                .one(&transaction)
                .await?;
            let Some(found) = found else {
                break None;
            };

            if found.tries < MAX_TRIES {
                break Some(found);
            }

            tracing::warn!(
                queue,
                seq = found.seq,
                "a job was not finished in {MAX_TRIES} tries and is moved to the dead letter queue"
            );
            let dead = dead_job::ActiveModel {
                queue: Set(found.queue.clone()),
                seq: Set(found.seq),
                job: Set(found.job),
            };
            dead_job::Entity::insert(dead)
                .exec_without_returning(&transaction)
                .await?;
            job::Entity::delete_by_id((found.queue, found.seq))
                .exec(&transaction)
                .await?;
        };

        if let Some(found) = &found {
            job::Entity::update_many()
                .col_expr(
                    job::Column::VisibleAt,
                    Expr::value(now + lease.as_millis() as i64),
                )
                .col_expr(job::Column::Tries, Expr::value(found.tries + 1))
                .filter(job::Column::Queue.eq(queue))
                .filter(job::Column::Seq.eq(found.seq))
                .exec(&transaction)
                .await?;
        }

        // This also runs when no job was found, because the loop may have moved some.
        transaction.commit().await?;

        Ok(found.map(|found| Claimed {
            receipt: found.seq.to_string(),
            job: found.job,
        }))
    }
}

#[async_trait]
impl Backend for DbEvents {
    async fn publish(&self, topic: &str, message: &[u8]) -> anyhow::Result<()> {
        let transaction = self.db.begin().await?;
        let seq = next(&transaction, EVENTS.to_owned()).await?;
        let event = event::ActiveModel {
            seq: Set(seq),
            topic: Set(topic.to_owned()),
            message: Set(message.to_owned()),
        };
        event::Entity::insert(event)
            .exec_without_returning(&transaction)
            .await?;
        transaction.commit().await?;

        Ok(())
    }

    fn subscribe(&self, topic: &str) -> BoxStream<'static, Vec<u8>> {
        let subscriber = self
            .topics
            .lock()
            .unwrap()
            .entry(topic.to_owned())
            .or_insert_with(|| broadcast::channel(BEHIND).0)
            .subscribe();

        // A subscriber that fell behind gets an error in place of what it missed, which ends
        // its stream here.
        Box::pin(BroadcastStream::new(subscriber).map_while(Result::ok))
    }

    async fn enqueue(&self, queue: &str, job: &[u8]) -> anyhow::Result<()> {
        let transaction = self.db.begin().await?;
        let seq = next(&transaction, format!("queue:{queue}")).await?;
        let job = job::ActiveModel {
            queue: Set(queue.to_owned()),
            seq: Set(seq),
            job: Set(job.to_owned()),
            visible_at: Set(0),
            tries: Set(0),
        };
        job::Entity::insert(job)
            .exec_without_returning(&transaction)
            .await?;
        transaction.commit().await?;
        self.enqueued.notify_waiters();

        Ok(())
    }

    async fn claim(&self, queue: &str, lease: Duration) -> anyhow::Result<Claimed> {
        loop {
            // Listening starts before the look at the table, so a job enqueued between
            // the look and the wait still wakes this worker.
            let enqueued = self.enqueued.notified();
            tokio::pin!(enqueued);
            enqueued.as_mut().enable();

            if let Some(claimed) = self.take(queue, lease).await? {
                return Ok(claimed);
            }

            tokio::select! {
                () = enqueued => {}
                () = tokio::time::sleep(self.every) => {}
            }
        }
    }

    async fn finish(&self, queue: &str, receipt: &str) -> anyhow::Result<()> {
        let seq: i64 = receipt.parse()?;
        job::Entity::delete_by_id((queue.to_owned(), seq))
            .exec(&self.db)
            .await?;

        Ok(())
    }
}
