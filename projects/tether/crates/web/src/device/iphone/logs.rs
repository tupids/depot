use async_trait::async_trait;
use futures_util::StreamExt;

use ios::instruments::RunningProcess;

use super::apps::{inside, text};
use super::instruments::with;
use super::{Iphone, front};
use crate::views::logs::{BREAK, Lines, Logs, Sources};
use android::logcat::Process;

#[async_trait(?Send)]
impl Logs for Iphone {
    fn sources(&self) -> Sources {
        Sources::DEVICE | Sources::FRONT
    }

    /// The relay keeps no lines from before it was opened, so there are none
    /// to start with.
    async fn follow(&self, _most: usize) -> Result<Lines, String> {
        // An entry over several lines stays one line of the log, with its
        // breaks as BREAK.
        let entries = front::entries(self).map(|entry| {
            entry.map(|entry| {
                entry
                    .trim_end_matches('\n')
                    .replace('\n', &BREAK.to_string())
            })
        });
        // The phone logs a lot, so whatever has come in is handed on at once.
        let batches = entries
            .ready_chunks(256)
            .map(|batch| batch.into_iter().collect::<Result<Vec<_>, _>>());

        Ok(Box::pin(batches))
    }

    /// An app's process is named by its bundle id, as the Logs view's app
    /// filter matches it the way an Android app's is named by its package.
    async fn processes(&self) -> Result<Vec<Process>, String> {
        Ok(self
            .running()
            .await?
            .into_iter()
            .map(|(process, bundle)| Process {
                pid: process.pid,
                name: bundle.unwrap_or(process.name),
            })
            .collect())
    }

    async fn front(&self) -> Result<Option<String>, String> {
        Ok(front::in_front(self))
    }
}

impl Iphone {
    /// Each running process, with its bundle id if it is an app.
    async fn running(&self) -> Result<Vec<(RunningProcess, Option<String>)>, String> {
        let apps = self.browse().await?;
        let running = with(self.link, &self.id, async |instruments| {
            instruments.processes().await
        })
        .await?;

        Ok(running
            .into_iter()
            .map(|process| {
                let bundle = apps
                    .iter()
                    .filter(|_| process.is_application)
                    .find(|app| {
                        text(app, "Path").is_some_and(|path| inside(&process.real_app_name, path))
                    })
                    .and_then(|app| text(app, "CFBundleIdentifier"))
                    .map(str::to_owned);

                (process, bundle)
            })
            .collect())
    }
}
