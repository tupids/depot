use std::rc::Rc;

use android::media;
use async_trait::async_trait;

use super::Android;
use super::files::failed;
use super::helper::Helper;
use crate::views::media::{Found, Library, Media, Medium};

#[async_trait(?Send)]
impl Library for Helper {
    async fn count(&self) -> Result<u64, String> {
        Helper::count(self).await
    }

    async fn page(&self, offset: usize, limit: usize) -> Result<Vec<Medium>, String> {
        Helper::page(self, offset, limit).await
    }

    async fn thumbnails(&self, paths: &[&str]) -> Result<Vec<Found>, String> {
        Helper::thumbnails(self, paths).await
    }

    async fn read(&self, path: &str, offset: u64, length: u64) -> Result<Vec<u8>, String> {
        Helper::read(self, path, offset, length).await
    }
}

#[async_trait(?Send)]
impl Media for Android {
    /// The helper runs until the last handle on it is dropped.
    async fn gallery(&self) -> Result<Rc<dyn Library>, String> {
        Ok(Rc::new(Helper::start(self.link, &self.adb().await).await?))
    }

    async fn add(&self, name: &str, file: &[u8]) -> Result<String, String> {
        media::add(&self.adb().await, name, file)
            .await
            .map_err(failed)
    }
}
