use std::rc::Rc;

use android::apps::Package;
pub(crate) use android::helper::Found;
use async_trait::async_trait;

use crate::device::unsupported;

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct Features: u8 {
        const MANAGES = 1 << 0;
        const CLEARS = 1 << 1;
        /// Its apps' files can be taken off it, as `Apps::pull` does.
        const PULLS = 1 << 2;
    }
}

/// Reads apps' names, versions and icons. The Apps view keeps one while it
/// is open, since starting one can be slow.
#[async_trait(?Send)]
pub(crate) trait Labeler {
    async fn apps(&self, ids: &[&str]) -> Result<Vec<Found>, String>;
}

#[async_trait(?Send)]
pub(crate) trait Apps {
    fn features(&self) -> Features {
        Features::empty()
    }

    async fn packages(&self) -> Result<Vec<Package>, String> {
        Err(unsupported("apps"))
    }

    async fn labels(&self) -> Result<Rc<dyn Labeler>, String> {
        Err(unsupported("app icons"))
    }

    /// The SHA-256 of the package's file.
    async fn sum(&self, _package: &Package) -> Result<String, String> {
        Err(unsupported("app sums"))
    }

    async fn open(&self, _id: &str) -> Result<(), String> {
        Err(unsupported("opening apps"))
    }

    async fn stop(&self, _id: &str) -> Result<(), String> {
        Err(unsupported("stopping apps"))
    }

    async fn install(&self, _id: &str) -> Result<(), String> {
        Err(unsupported("installing apps"))
    }

    async fn clear(&self, _id: &str) -> Result<(), String> {
        Err(unsupported("clearing app data"))
    }

    async fn uninstall(&self, _id: &str) -> Result<(), String> {
        Err(unsupported("uninstalling apps"))
    }

    async fn pull(&self, _id: &str) -> Result<Vec<u8>, String> {
        Err(unsupported("pulling apps"))
    }
}
