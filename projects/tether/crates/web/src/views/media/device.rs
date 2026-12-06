use std::rc::Rc;

pub(crate) use android::helper::{Found, Medium};
use async_trait::async_trait;

use crate::device::unsupported;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub(crate) path: String,
    pub(crate) size: u64,
    pub(crate) changed: String,
}

impl Item {
    pub(crate) fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// Lists a device's pictures and videos, newest first, and reads them.
#[async_trait(?Send)]
pub(crate) trait Library {
    async fn count(&self) -> Result<u64, String>;

    async fn page(&self, offset: usize, limit: usize) -> Result<Vec<Medium>, String>;

    /// Each found by its path. One without a thumbnail is read whole if it
    /// is small.
    async fn thumbnails(&self, paths: &[&str]) -> Result<Vec<Found>, String>;

    /// Up to `length` bytes from `offset`, fewer at the end of the file.
    async fn read(&self, path: &str, offset: u64, length: u64) -> Result<Vec<u8>, String>;

    /// False where the device keeps its own library of them, as an iPhone's
    /// Photos does, so the page adds and deletes nothing.
    fn changes(&self) -> bool {
        true
    }
}

#[async_trait(?Send)]
pub(crate) trait Media {
    async fn gallery(&self) -> Result<Rc<dyn Library>, String> {
        Err(unsupported("media"))
    }

    /// Returns where on the device the file was put.
    async fn add(&self, _name: &str, _file: &[u8]) -> Result<String, String> {
        Err(unsupported("media"))
    }
}
