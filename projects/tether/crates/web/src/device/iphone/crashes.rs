use std::pin::pin;
use std::time::Duration;

use android::crashes::{Crash, Kind};
use async_trait::async_trait;
use futures_util::future::{select, try_join_all};
use ios::idevice::afc::AfcClient;
use ios::idevice::afc::opcode::AfcFopenMode;

use super::Iphone;
use crate::util::sleep;
use crate::views::crashes::Crashes;

/// An AFC view of the folder the phone keeps its reports in.
const REPORTS: &str = "com.apple.crashreportcopymobile";
/// Moves the reports made since into that folder, and says `ping` once done.
const MOVER: &str = "com.apple.crashreportmover";
/// Each report is read whole, and a phone can keep hundreds.
const MOST: usize = 100;
/// The AFC connections reading reports at once. One connection answers one
/// request at a time.
const READERS: usize = 4;
/// The mover can take a while with many reports. The ones it has not moved
/// by then are listed on the next load.
const MOVING: Duration = Duration::from_secs(2);

fn failed(error: impl std::fmt::Display) -> String {
    format!("crashes failed: {error}")
}

#[async_trait(?Send)]
impl Crashes for Iphone {
    async fn crashes(&self) -> Result<Vec<Crash>, String> {
        // The reports already moved are still shown when moving fails.
        if let Ok(mut mover) = self.service(MOVER).await {
            let moved = mover.read_raw(4);

            select(pin!(moved), pin!(sleep(MOVING))).await;
        }

        let mut found: Vec<(String, Crash)> = AfcClient::new(self.service(REPORTS).await?)
            .list_dir("/")
            .await
            .map_err(failed)?
            .into_iter()
            .filter_map(|name| {
                let crash = named(&name)?;

                Some((name, crash))
            })
            .collect();

        found.sort_by(|(_, one), (_, other)| other.when.cmp(&one.when));
        found.truncate(MOST);

        let mut shares: Vec<Vec<(String, Crash)>> = vec![Vec::new(); READERS];

        for (at, report) in found.into_iter().enumerate() {
            shares[at % READERS].push(report);
        }

        let read = try_join_all(shares.into_iter().map(|share| self.read_reports(share))).await?;
        let mut crashes: Vec<Crash> = read.into_iter().flatten().collect();

        crashes.sort_by(|one, other| other.when.cmp(&one.when));

        Ok(crashes)
    }
}

impl Iphone {
    async fn read_reports(&self, share: Vec<(String, Crash)>) -> Result<Vec<Crash>, String> {
        if share.is_empty() {
            return Ok(Vec::new());
        }

        let mut afc = AfcClient::new(self.service(REPORTS).await?);
        let mut crashes = Vec::with_capacity(share.len());

        // A report that cannot be read is left out, since the phone deletes
        // old ones by itself, which may be after the listing.
        for (name, mut crash) in share {
            let Ok(mut file) = afc.open(format!("/{name}"), AfcFopenMode::RdOnly).await else {
                continue;
            };
            let read = file.read_entire().await;

            // The phone keeps a file open until it is closed.
            let _ = file.close().await;

            if let Ok(read) = read {
                crash.text = String::from_utf8_lossy(&read).into_owned();
                crashes.push(crash);
            }
        }

        Ok(crashes)
    }
}

/// A report is named `<process>-<YYYY-MM-DD-HHMMSS>.ips`. Other files there,
/// such as analytics logs, are not crashes.
fn named(name: &str) -> Option<Crash> {
    let stem = name.strip_suffix(".ips")?;
    let mut parts = stem.rsplitn(5, '-');
    let time = parts.next()?;
    let day = parts.next()?;
    let month = parts.next()?;
    let year = parts.next()?;
    let process = parts.next()?;

    if time.len() != 6 || !time.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    Some(Crash {
        when: format!(
            "{year}-{month}-{day} {}:{}:{}",
            &time[..2],
            &time[2..4],
            &time[4..]
        ),
        kind: Kind::Crash,
        process: Some(process.to_owned()),
        text: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_known_by_its_name() {
        let crash = named("SpringBoard-2026-11-20-081350.ips").unwrap();

        assert_eq!(crash.when, "2026-11-20 08:13:50");
        assert_eq!(crash.process.as_deref(), Some("SpringBoard"));
        assert!(named("Analytics-2026-11-20-081350.ips.ca.synced").is_none());
        assert!(named("Retired").is_none());
    }
}
