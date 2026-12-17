//! The API of brawl, which its panel calls as the methods of one trait per concept.
//!
//! The server implements the traits, and the panel calls the clients remoc makes from them.
//! Every call travels over one connection, and [`Api`] is what the server hands over when
//! that connection opens.

use remoc::RemoteSend;
use remoc::prelude::*;
use remoc::rtc::CallError;
use serde::{Deserialize, Serialize};

pub use brawl_server_api_types::*;

#[derive(Clone, Debug, thiserror::Error, Serialize, Deserialize)]
pub enum Error {
    /// The thing asked for does not exist, or the caller may not see it. The two are not told
    /// apart, so a caller cannot learn that a private repository exists.
    #[error("not found")]
    NotFound,
    #[error("the server could not answer")]
    Internal,
    #[error("the call did not reach the server: {0}")]
    Call(CallError),
}

impl From<CallError> for Error {
    fn from(error: CallError) -> Self {
        Error::Call(error)
    }
}

/// A state, and every change made to it after it was read. Dropping this ends the watch.
///
/// The server ends `changes` once the state is gone or the caller may no longer see it. The
/// caller then asks again, and gets what it may see now.
#[derive(Debug, Serialize, Deserialize)]
#[serde(bound(
    serialize = "T: Serialize, T::Change: RemoteSend",
    deserialize = "T: Deserialize<'de>, T::Change: RemoteSend"
))]
pub struct Watch<T: Watchable> {
    pub state: T,
    pub changes: rch::mpsc::Receiver<T::Change>,
}

impl<T: Watchable> Watch<T>
where
    T::Change: RemoteSend,
{
    /// Waits for the next change and applies it to `state`. This returns false once the
    /// watch has ended.
    pub async fn changed(&mut self) -> bool {
        match self.changes.recv().await {
            Ok(Some(change)) => {
                self.state.apply(change);

                true
            }
            _ => false,
        }
    }
}

#[rtc::remote]
pub trait Sessions {
    /// The user who is signed in, if anyone is.
    async fn current(&self) -> Result<Option<User>, Error>;

    /// Ends the session of the caller. Calls on this connection are anonymous from then on.
    async fn logout(&self) -> Result<(), Error>;
}

#[rtc::remote]
pub trait Repositories {
    /// The repositories the caller can see.
    async fn list(&self) -> Result<Watch<Vec<Repository>>, Error>;

    async fn get(&self, id: RepositoryId) -> Result<Watch<RepositoryState>, Error>;
}

/// Everything a connection can call.
#[derive(Clone, Serialize, Deserialize)]
pub struct Api {
    pub sessions: SessionsClient,
    pub repositories: RepositoriesClient,
}
