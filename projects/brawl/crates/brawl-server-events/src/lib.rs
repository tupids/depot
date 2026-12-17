//! The topics and queues the copies of the brawl server reach each other through.
//!
//! A [`Topic`] fans out: every subscriber on every copy gets each message, and a message
//! nobody was listening for is gone. It is for telling open pages that something changed.
//!
//! A [`Queue`] hands each job to one worker and keeps it until that worker is done, so a job
//! survives a server that stops in the middle of it. It is for work that must happen.
//!
//! A [`Backend`] carries both as bytes. [`Events`] is what the server uses, and it only takes
//! the message a topic names and the job a queue names.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// A place messages are published to. The type of a topic fixes the type of its messages.
pub trait Topic: Send + Sync {
    type Message: Serialize + DeserializeOwned + Send + 'static;

    /// The name publishers and subscribers of this topic meet at.
    fn name(&self) -> String;
}

/// A line of jobs. The type of a queue fixes the type of its jobs.
pub trait Queue: Send + Sync {
    type Job: Serialize + DeserializeOwned + Send + 'static;

    const NAME: &'static str;
}

/// A job a worker holds for the length of its lease.
pub struct Claimed {
    /// The value `finish` takes to remove the job.
    pub receipt: String,
    pub job: Vec<u8>,
}

/// The carrier of messages and jobs between the copies of the server.
#[async_trait]
pub trait Backend: Send + Sync + 'static {
    /// Sends `message` to every subscriber of `topic`, on every copy of the server.
    async fn publish(&self, topic: &str, message: &[u8]) -> anyhow::Result<()>;

    /// The messages published to `topic` after this call.
    ///
    /// The stream may start with messages published shortly before the call. It ends if the
    /// reader falls too far behind, and the reader then starts over.
    fn subscribe(&self, topic: &str) -> BoxStream<'static, Vec<u8>>;

    /// Adds `job` to `queue`. Once this returns the job is kept until a worker finishes it.
    async fn enqueue(&self, queue: &str, job: &[u8]) -> anyhow::Result<()>;

    /// Waits for a job of `queue` and takes it. No other worker gets the job for `lease`.
    /// A job that is not finished by then is handed out again.
    ///
    /// A job that keeps coming back is the backend's to deal with. A backend with a dead
    /// letter queue moves the job there once it was handed out too often.
    async fn claim(&self, queue: &str, lease: Duration) -> anyhow::Result<Claimed>;

    /// Removes a job that is done.
    async fn finish(&self, queue: &str, receipt: &str) -> anyhow::Result<()>;
}

#[derive(Clone)]
pub struct Events(Arc<dyn Backend>);

impl Events {
    pub fn new(backend: impl Backend) -> Self {
        Events(Arc::new(backend))
    }

    pub async fn publish<T: Topic>(&self, topic: &T, message: &T::Message) -> anyhow::Result<()> {
        let message = serde_json::to_vec(message)?;

        self.0.publish(&topic.name(), &message).await
    }

    /// The messages published to `topic` after this call. See [`Backend::subscribe`].
    pub fn subscribe<T: Topic>(&self, topic: &T) -> BoxStream<'static, T::Message> {
        let name = topic.name();

        self.0
            .subscribe(&name)
            .filter_map(move |message| {
                // During a rollout a newer copy can publish what this one cannot read yet.
                let read = serde_json::from_slice(&message)
                    .inspect_err(
                        |error| tracing::warn!(topic = name, %error, "cannot read a message"),
                    )
                    .ok();

                async move { read }
            })
            .boxed()
    }

    pub async fn enqueue<Q: Queue>(&self, _queue: Q, job: &Q::Job) -> anyhow::Result<()> {
        let job = serde_json::to_vec(job)?;

        self.0.enqueue(Q::NAME, &job).await
    }

    /// Does the jobs of `queue` one after another, and never returns.
    ///
    /// A job whose `work` fails, or that outlives `lease`, is done again later, here or on
    /// another copy. `work` therefore has to give the same result when it runs twice.
    pub async fn work<Q, F, Fut>(&self, _queue: Q, lease: Duration, work: F)
    where
        Q: Queue,
        F: Fn(Q::Job) -> Fut,
        Fut: Future<Output = anyhow::Result<()>>,
    {
        loop {
            let claimed = match self.0.claim(Q::NAME, lease).await {
                Ok(claimed) => claimed,
                Err(error) => {
                    tracing::warn!(queue = Q::NAME, %error, "cannot take a job");
                    tokio::time::sleep(Duration::from_secs(1)).await;

                    continue;
                }
            };

            // During a rollout a newer copy can enqueue what this one cannot read yet. The
            // job stays, and a copy that can read it takes it after the lease.
            let job = match serde_json::from_slice(&claimed.job) {
                Ok(job) => job,
                Err(error) => {
                    tracing::warn!(queue = Q::NAME, %error, "cannot read a job");

                    continue;
                }
            };

            if let Err(error) = work(job).await {
                tracing::warn!(queue = Q::NAME, %error, "a job failed and is tried again");

                continue;
            }

            if let Err(error) = self.0.finish(Q::NAME, &claimed.receipt).await {
                tracing::warn!(queue = Q::NAME, %error, "cannot remove a finished job");
            }
        }
    }
}
