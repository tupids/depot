use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use futures_util::lock::Mutex;
use ios::instruments::Instruments;
use protocol::DeviceId;

use crate::link::Link;

thread_local! {
    /// One connection per phone stays open. The phone drops a simulated place
    /// once the connection that set it closes, and opening the tunnel takes
    /// several round trips.
    static HELD: RefCell<HashMap<DeviceId, Rc<Mutex<Option<Instruments>>>>> =
        RefCell::default();
}

/// A connection that failed is opened again on the next call, as after the
/// phone was plugged back in.
pub(super) async fn with<T, E: std::fmt::Display>(
    link: Link,
    id: &DeviceId,
    run: impl AsyncFnOnce(&mut Instruments) -> Result<T, E>,
) -> Result<T, String> {
    let held = HELD.with_borrow_mut(|held| held.entry(id.clone()).or_default().clone());
    let mut held = held.lock().await;
    let mut instruments = match held.take() {
        Some(instruments) => instruments,
        None => {
            let tunnel = link.ios_open(id.clone(), ios::input::TUNNEL).await?;

            Instruments::open(tunnel)
                .await
                .map_err(|error| format!("{error:#}"))?
        }
    };
    let done = run(&mut instruments).await;

    if done.is_ok() {
        *held = Some(instruments);
    }

    done.map_err(|error| format!("{error:#}"))
}
