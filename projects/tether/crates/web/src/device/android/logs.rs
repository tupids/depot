use adb::Input;
use android::logcat::{self, Process};
use async_trait::async_trait;
use futures_util::{StreamExt, stream};
use leptos::task::spawn_local;

use super::Android;
use crate::device::emulator_output;
use crate::link::usb::Phone;
use crate::views::logs::{BREAK, Lines, Logs, Sources};

/// Ends logcat when dropped. Dropping its input alone would leave the
/// pending read waiting.
struct Stop(Option<Input<Phone>>);

impl Drop for Stop {
    fn drop(&mut self) {
        if let Some(input) = self.0.take() {
            spawn_local(async move {
                let _ = input.shut().await;
            });
        }
    }
}

fn failed(error: impl std::fmt::Display) -> String {
    format!("log failed: {error:#}")
}

#[async_trait(?Send)]
impl Logs for Android {
    fn sources(&self) -> Sources {
        if self.id.is_emulator() {
            Sources::DEVICE | Sources::FRONT | Sources::OUTPUT
        } else {
            Sources::DEVICE | Sources::FRONT
        }
    }

    async fn follow(&self, most: usize) -> Result<Lines, String> {
        let device = self.adb().await;
        let logcat::Following { kept, stop, lines } =
            logcat::follow(&device, most).await.map_err(failed)?;
        let new = stream::unfold((lines, Stop(Some(stop))), |(mut lines, stop)| async move {
            match lines.next().await {
                Ok(Some(new)) => Some((Ok(joined(new)), (lines, stop))),
                Ok(None) => None,
                Err(error) => Some((Err(failed(error)), (lines, stop))),
            }
        });

        Ok(Box::pin(stream::iter([Ok(joined(kept))]).chain(new)))
    }

    async fn processes(&self) -> Result<Vec<Process>, String> {
        logcat::processes(&self.adb().await).await.map_err(failed)
    }

    async fn front(&self) -> Result<Option<String>, String> {
        let front = logcat::front(&self.adb().await).await.map_err(failed)?;

        // logcat gives an empty package name on the home screen.
        Ok(Some(front).filter(|package| !package.is_empty()))
    }

    async fn output(&self) -> Result<String, String> {
        emulator_output(self.link, &self.id).await
    }
}

/// logcat prints each line of a message with the message's header, so lines
/// in a row with the same header are one entry, its lines joined by
/// [`BREAK`] as the Logs view keeps an entry. A message split across two reads
/// stays two entries. The text format marks no end of a message, so two
/// messages from one process with the same tag and level in the same
/// millisecond become one entry. logcat's binary format (`-B`) would keep them
/// apart.
fn joined(lines: Vec<String>) -> Vec<String> {
    let mut entries: Vec<String> = Vec::with_capacity(lines.len());
    let head = |line: &str| line.split_once("): ").map(|(head, _)| head.len());

    for line in lines {
        if let Some(last) = entries.last_mut()
            && let Some(at) = head(&line)
            && head(last.lines().next().unwrap_or_default()) == Some(at)
            && last.starts_with(&line[..at])
        {
            last.push(BREAK);
            last.push_str(&line[at + 3..]);

            continue;
        }

        entries.push(line);
    }

    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_over_several_lines_is_one_entry() {
        let lines = [
            "11-20 01:47:12.345 E/AndroidRuntime(  668): FATAL EXCEPTION: main",
            "11-20 01:47:12.345 E/AndroidRuntime(  668): \tat Main.run",
            "11-20 01:47:12.346 I/Other(  669): next",
        ];

        assert_eq!(
            joined(lines.map(str::to_owned).into()),
            [
                "11-20 01:47:12.345 E/AndroidRuntime(  668): FATAL EXCEPTION: main\u{2028}\tat Main.run",
                "11-20 01:47:12.346 I/Other(  669): next",
            ]
        );
    }
}
