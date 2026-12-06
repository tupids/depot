//! The pictures and videos in the phone's camera roll, read through AFC as
//! files. Photos keeps its own library of them, so nothing is added or
//! deleted here.

use std::rc::Rc;

use async_trait::async_trait;
use futures_util::lock::Mutex;
use ios::idevice::afc::AfcClient;

use super::Iphone;
use super::files::{names, read_file};
use crate::views::media::{Found, Library, Media, Medium};

/// Photos keeps small JPEGs of the camera roll under this folder, each in a
/// folder named by the item's own path. An item without one is read whole
/// instead, if it is small.
const THUMBNAILS: &str = "/PhotoData/Thumbnails/V2";

const PICTURES: [&str; 7] = ["jpg", "jpeg", "heic", "heif", "png", "gif", "dng"];
const VIDEOS: [&str; 3] = ["mov", "mp4", "m4v"];

fn failed(error: impl std::fmt::Display) -> String {
    format!("media failed: {error}")
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, extension)| extension.to_lowercase())
        .unwrap_or_default()
}

/// The camera roll keeps edits beside the pictures, as `.AAE` files, which
/// are left out.
fn shown(name: &str) -> bool {
    let extension = extension(name);

    PICTURES.contains(&extension.as_str()) || VIDEOS.contains(&extension.as_str())
}

struct Roll {
    phone: Iphone,
    /// One connection serves every call, one at a time.
    afc: Mutex<Option<AfcClient>>,
    /// The paths as last listed, newest first. The view asks for the count
    /// and the first page at once, so whichever comes first lists them.
    listed: Mutex<Option<Vec<String>>>,
}

impl Roll {
    /// The connection is dropped when a call through it fails, and opened
    /// again by the next.
    async fn with<T>(
        &self,
        run: impl AsyncFnOnce(&mut AfcClient) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut held = self.afc.lock().await;
        let mut afc = match held.take() {
            Some(afc) => afc,
            None => self.phone.afc().await?,
        };
        let done = run(&mut afc).await;

        if done.is_ok() {
            *held = Some(afc);
        }

        done
    }
}

/// The camera roll's folders are named like `100APPLE` and its files like
/// `IMG_0042.HEIC`, both counting up, so the names sort newest last.
async fn listing(afc: &mut AfcClient) -> Result<Vec<String>, String> {
    let mut folders = names(afc, "/DCIM").await?;
    let mut paths = Vec::new();

    folders.sort_unstable_by(|one, other| other.cmp(one));

    for folder in folders {
        let at = format!("/DCIM/{folder}");
        // A file, or a folder that cannot be read, holds nothing to show.
        let mut files = names(afc, &at).await.unwrap_or_default();

        files.retain(|name| shown(name));
        files.sort_unstable_by(|one, other| other.cmp(one));
        paths.extend(files.into_iter().map(|name| format!("{at}/{name}")));
    }

    Ok(paths)
}

#[async_trait(?Send)]
impl Library for Roll {
    async fn count(&self) -> Result<u64, String> {
        let mut listed = self.listed.lock().await;
        let paths = self.with(async |afc| listing(afc).await).await?;
        let count = paths.len() as u64;

        *listed = Some(paths);

        Ok(count)
    }

    async fn page(&self, offset: usize, limit: usize) -> Result<Vec<Medium>, String> {
        let paths: Vec<String> = {
            let mut listed = self.listed.lock().await;

            if listed.is_none() {
                *listed = Some(self.with(async |afc| listing(afc).await).await?);
            }

            listed
                .iter()
                .flatten()
                .skip(offset)
                .take(limit)
                .cloned()
                .collect()
        };

        self.with(async |afc| {
            let mut page = Vec::with_capacity(paths.len());

            for path in paths {
                // A file gone since the listing is left out.
                let Ok(info) = afc.get_file_info(path.as_str()).await else {
                    continue;
                };

                page.push(Medium {
                    video: VIDEOS.contains(&extension(&path).as_str()),
                    size: info.size as u64,
                    changed: u64::try_from(info.modified.and_utc().timestamp()).unwrap_or(0),
                    id: 0,
                    path,
                });
            }

            Ok(page)
        })
        .await
    }

    /// One without a thumbnail on the phone comes back without an image, and
    /// the Media view then reads it whole if it is small.
    async fn thumbnails(&self, paths: &[&str]) -> Result<Vec<Found>, String> {
        self.with(async |afc| {
            let mut found = Vec::with_capacity(paths.len());

            for path in paths {
                let folder = format!("{THUMBNAILS}{path}");
                let jpeg = names(afc, &folder)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .find(|name| extension(name) == "jpg");
                let image = match jpeg {
                    Some(name) => read_file(afc, &format!("{folder}/{name}")).await.map(Some),
                    None => Ok(None),
                };

                found.push(Found {
                    id: (*path).to_owned(),
                    label: None,
                    version: None,
                    image,
                });
            }

            Ok(found)
        })
        .await
    }

    /// A file deleted from the camera roll through AFC stays in Photos' own
    /// library as a broken item.
    fn changes(&self) -> bool {
        false
    }

    async fn read(&self, path: &str, offset: u64, length: u64) -> Result<Vec<u8>, String> {
        let length = usize::try_from(length).map_err(failed)?;

        self.with(async |afc| {
            ios::afc::read_range(afc, path, offset, length)
                .await
                .map_err(|error| format!("{error:#}"))
        })
        .await
    }
}

#[async_trait(?Send)]
impl Media for Iphone {
    async fn gallery(&self) -> Result<Rc<dyn Library>, String> {
        Ok(Rc::new(Roll {
            phone: self.clone(),
            afc: Mutex::new(None),
            listed: Mutex::new(None),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_and_videos_are_shown() {
        assert!(shown("IMG_0042.HEIC"));
        assert!(shown("IMG_0043.MOV"));
        assert!(!shown("IMG_E0042.AAE"));
        assert!(!shown(".MISC"));
    }
}
