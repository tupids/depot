//! The phone's media partition, through AFC. Its root is the media folder
//! (`/private/var/mobile/Media`), so the paths shown start there.

use async_trait::async_trait;
use ios::idevice::IdeviceError;
use ios::idevice::afc::AfcClient;
use ios::idevice::afc::errors::AfcError;
use ios::idevice::afc::opcode::AfcFopenMode;

use super::Iphone;
use crate::views::files::{Entry, Files};

const AFC: &str = "com.apple.afc";
/// As many as Android's search gives (crates/android/src/files.rs).
const FOUND: usize = 200;

fn failed(error: impl std::fmt::Display) -> String {
    format!("files failed: {error}")
}

impl Iphone {
    pub(super) async fn afc(&self) -> Result<AfcClient, String> {
        Ok(AfcClient::new(self.service(AFC).await?))
    }
}

/// The names in a folder, without `.` and `..`.
pub(super) async fn names(afc: &mut AfcClient, path: &str) -> Result<Vec<String>, String> {
    let mut names = afc.list_dir(path).await.map_err(failed)?;

    names.retain(|name| name != "." && name != "..");

    Ok(names)
}

fn joined(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

/// True for a folder, None for nothing there.
async fn kind(afc: &mut AfcClient, path: &str) -> Result<Option<bool>, String> {
    match afc.get_file_info(path).await {
        Ok(info) => Ok(Some(info.st_ifmt == "S_IFDIR")),
        Err(IdeviceError::Afc(AfcError::ObjectNotFound)) => Ok(None),
        Err(error) => Err(failed(error)),
    }
}

pub(super) async fn read_file(afc: &mut AfcClient, path: &str) -> Result<Vec<u8>, String> {
    let mut file = afc.open(path, AfcFopenMode::RdOnly).await.map_err(failed)?;
    let read = file.read_entire().await;

    // The phone keeps a file open until it is closed.
    file.close().await.map_err(failed)?;
    read.map_err(failed)
}

/// Local time, in the form `ls -l` prints on Android.
fn changed(milliseconds: f64) -> String {
    let date = js_sys::Date::new(&milliseconds.into());

    format!(
        "{}-{:02}-{:02} {:02}:{:02}",
        date.get_full_year(),
        date.get_month() + 1,
        date.get_date(),
        date.get_hours(),
        date.get_minutes()
    )
}

#[async_trait(?Send)]
impl Files for Iphone {
    async fn places(&self) -> Result<Vec<(String, String)>, String> {
        Ok([
            ("/", "Media"),
            ("/DCIM", "Camera"),
            ("/Downloads", "Downloads"),
        ]
        .map(|(path, label)| (path.to_owned(), label.to_owned()))
        .into())
    }

    async fn list(&self, path: &str) -> Result<Vec<Entry>, String> {
        let mut afc = self.afc().await?;
        let mut entries = Vec::new();

        for name in names(&mut afc, path).await? {
            // An entry gone since the folder was listed is left out.
            let Ok(info) = afc.get_file_info(joined(path, &name)).await else {
                continue;
            };

            entries.push(Entry {
                folder: info.st_ifmt == "S_IFDIR",
                size: info.size as u64,
                changed: changed(info.modified.and_utc().timestamp_millis() as f64),
                name,
            });
        }

        entries.sort_by(|one, other| {
            other
                .folder
                .cmp(&one.folder)
                .then_with(|| one.name.cmp(&other.name))
        });

        Ok(entries)
    }

    async fn find(&self, path: &str, sought: &str) -> Result<Vec<(String, bool)>, String> {
        let mut afc = self.afc().await?;
        let sought = sought.to_lowercase();
        let mut found = Vec::new();
        // Paths from `path`, which itself is "".
        let mut folders = vec![String::new()];

        while let Some(folder) = folders.pop() {
            let here = if folder.is_empty() {
                path.to_owned()
            } else {
                joined(path, &folder)
            };

            // A folder that cannot be read is passed over, as `find` does.
            for name in names(&mut afc, &here).await.unwrap_or_default() {
                let at = if folder.is_empty() {
                    name.clone()
                } else {
                    joined(&folder, &name)
                };
                let is_folder = kind(&mut afc, &joined(path, &at)).await? == Some(true);

                if name.to_lowercase().contains(&sought) {
                    found.push((at.clone(), is_folder));

                    if found.len() == FOUND {
                        return Ok(found);
                    }
                }

                if is_folder {
                    folders.push(at);
                }
            }
        }

        Ok(found)
    }

    async fn entry_kind(&self, path: &str) -> Result<Option<bool>, String> {
        kind(&mut self.afc().await?, path).await
    }

    async fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let mut afc = self.afc().await?;

        if kind(&mut afc, path).await? != Some(true) {
            return read_file(&mut afc, path).await;
        }

        let top = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("files");
        let top = if top.is_empty() { "Media" } else { top };
        let mut tar = Vec::new();
        let mut folders = vec![(path.to_owned(), top.to_owned())];

        while let Some((folder, inside)) = folders.pop() {
            tar_entry(&mut tar, &inside, None)?;

            for name in names(&mut afc, &folder).await? {
                let on_phone = joined(&folder, &name);
                let in_tar = joined(&inside, &name);

                match kind(&mut afc, &on_phone).await? {
                    Some(true) => folders.push((on_phone, in_tar)),
                    Some(false) => {
                        let data = read_file(&mut afc, &on_phone).await?;

                        tar_entry(&mut tar, &in_tar, Some(&data))?;
                    }
                    None => {}
                }
            }
        }

        // A tar ends with two empty blocks.
        tar.resize(tar.len() + 1024, 0);

        Ok(tar)
    }

    /// Written beside the file first, so a write cut short leaves the old one.
    async fn write(&self, path: &str, file: &[u8]) -> Result<(), String> {
        let mut afc = self.afc().await?;
        let part = format!("{path}.part");
        let mut opened = afc
            .open(part.as_str(), AfcFopenMode::WrOnly)
            .await
            .map_err(failed)?;
        let written = opened.write_entire(file).await;

        opened.close().await.map_err(failed)?;

        if let Err(error) = written {
            let _ = afc.remove(part).await;

            return Err(failed(error));
        }

        afc.rename(part, path).await.map_err(failed)
    }

    async fn delete(&self, path: &str) -> Result<(), String> {
        self.afc().await?.remove_all(path).await.map_err(failed)
    }
}

/// Adds a ustar entry: a file with its bytes, or a folder for `None`.
fn tar_entry(tar: &mut Vec<u8>, path: &str, data: Option<&[u8]>) -> Result<(), String> {
    let mut header = [0u8; 512];
    let path = match data {
        Some(_) => path.to_owned(),
        None => format!("{path}/"),
    };
    // A path past 100 bytes is split at a `/` into a prefix and a name.
    let (prefix, name) = if path.len() <= 100 {
        ("", path.as_str())
    } else {
        path.char_indices()
            .filter(|(at, c)| *c == '/' && *at <= 155 && path.len() - at - 1 <= 100)
            .map(|(at, _)| (&path[..at], &path[at + 1..]))
            .next()
            .ok_or_else(|| format!("files failed: path too long for a tar: {path}"))?
    };
    let size = data.map_or(0, <[u8]>::len);
    let mut put = |at: usize, value: &[u8]| header[at..at + value.len()].copy_from_slice(value);

    put(0, name.as_bytes());
    put(
        100,
        if data.is_some() {
            b"0000644\0"
        } else {
            b"0000755\0"
        },
    );
    put(108, b"0000000\0");
    put(116, b"0000000\0");
    put(124, format!("{size:011o}\0").as_bytes());
    put(136, b"00000000000\0");
    put(148, b"        ");
    put(156, if data.is_some() { b"0" } else { b"5" });
    put(257, b"ustar\0");
    put(263, b"00");
    put(345, prefix.as_bytes());

    let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();

    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    tar.extend_from_slice(&header);

    if let Some(data) = data {
        tar.extend_from_slice(data);
        tar.resize(tar.len().next_multiple_of(512), 0);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tar_entry_has_a_valid_header() {
        let mut tar = Vec::new();

        tar_entry(&mut tar, "DCIM/a.txt", Some(b"hello")).unwrap();

        assert_eq!(tar.len(), 1024);
        assert_eq!(&tar[..10], b"DCIM/a.txt");
        assert_eq!(&tar[124..136], b"00000000005\0");
        assert_eq!(&tar[257..263], b"ustar\0");
        assert_eq!(&tar[512..517], b"hello");

        // The checksum counts its own field as spaces.
        let mut blank = tar[..512].to_vec();
        blank[148..156].copy_from_slice(b"        ");
        let sum: u32 = blank.iter().map(|byte| u32::from(*byte)).sum();

        assert_eq!(&tar[148..156], format!("{sum:06o}\0 ").as_bytes());
    }

    #[test]
    fn a_long_path_is_split_into_a_prefix() {
        let mut tar = Vec::new();
        let path = format!("{}/{}", "a".repeat(120), "b".repeat(90));

        tar_entry(&mut tar, &path, Some(b"")).unwrap();

        assert_eq!(&tar[..90], "b".repeat(90).as_bytes());
        assert_eq!(&tar[345..465], "a".repeat(120).as_bytes());
    }
}
