use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use ios::idevice::syslog_relay::SyslogRelayClient;
use leptos::task::spawn_local;
use protocol::DeviceId;

use super::Iphone;

const SYSLOG: &str = "com.apple.syslog_relay";

/// In milliseconds. The Logs view asks every 3 seconds (views/logs/front.rs),
/// so a phone not asked for this long has lost its view. It is looked at as
/// each log entry comes, so the connection may stay a little longer.
const IDLE: f64 = 30_000.0;

/// The phone's log, read once and shared by the Logs view and the front app.
#[derive(Default)]
struct Watch {
    running: bool,
    /// Milliseconds since 1970.
    asked: f64,
    /// The bundle id of the app in front. None until the front app has
    /// changed since the relay opened.
    front: Option<String>,
    /// The Logs views following the log.
    followers: Vec<UnboundedSender<Result<String, String>>>,
}

thread_local! {
    static WATCHING: RefCell<HashMap<DeviceId, Rc<RefCell<Watch>>>> = RefCell::default();
}

/// The app in front. Asking keeps the relay open a while.
pub(super) fn in_front(iphone: &Iphone) -> Option<String> {
    let watch = start(iphone);
    let mut state = watch.borrow_mut();

    state.asked = js_sys::Date::now();
    state.front.clone()
}

/// Each log entry from now on, until the relay fails.
pub(super) fn entries(iphone: &Iphone) -> UnboundedReceiver<Result<String, String>> {
    let (sender, receiver) = unbounded();

    start(iphone).borrow_mut().followers.push(sender);

    receiver
}

/// Opens the phone's relay if it is not open. It closes once it fails, or
/// once nothing follows it and the front app was not asked for a while.
fn start(iphone: &Iphone) -> Rc<RefCell<Watch>> {
    let watch =
        WATCHING.with_borrow_mut(|watching| watching.entry(iphone.id.clone()).or_default().clone());
    let mut state = watch.borrow_mut();

    if !state.running {
        state.running = true;
        state.asked = js_sys::Date::now();

        let watched = watch.clone();
        let iphone = iphone.clone();

        spawn_local(async move {
            let ended = relay(&iphone, &watched).await;
            let mut state = watched.borrow_mut();

            if let Err(error) = ended {
                for follower in state.followers.drain(..) {
                    let _ = follower.unbounded_send(Err(error.clone()));
                }
            }

            state.running = false;
            state.front = None;
        });
    }

    drop(state);

    watch
}

async fn relay(iphone: &Iphone, watched: &RefCell<Watch>) -> Result<(), String> {
    let mut relay = SyslogRelayClient::new(
        iphone
            .service(SYSLOG)
            .await
            .map_err(|error| format!("log failed: {error}"))?,
    );

    loop {
        let entry = relay
            .next()
            .await
            .map_err(|error| format!("log failed: {error}"))?;
        let mut watch = watched.borrow_mut();

        if let Some(bundle) = fronted(&entry)
            && watch.front.as_deref() != Some(bundle)
        {
            watch.front = Some(bundle.to_owned());
        }

        watch
            .followers
            .retain(|follower| follower.unbounded_send(Ok(entry.clone())).is_ok());

        if watch.followers.is_empty() && js_sys::Date::now() - watch.asked >= IDLE {
            return Ok(());
        }
    }
}

/// CommCenter logs `front app: <bundle id>` each time another app comes to
/// the front. It logs nothing when the home screen does.
fn fronted(entry: &str) -> Option<&str> {
    let first = entry.lines().next()?;
    let (head, message) = first.split_once(">: ")?;

    if !head.contains(" CommCenter") {
        return None;
    }

    // CommCenter indents its messages.
    message
        .trim_start()
        .strip_prefix("front app: ")?
        .split_whitespace()
        .next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_app_is_read_from_commcenter() {
        assert_eq!(
            fronted(
                "Dec  6 13:10:43 iPhone CommCenter[90] <Notice>:         front app: com.apple.AppStore"
            ),
            Some("com.apple.AppStore")
        );
        assert_eq!(
            fronted("Dec  6 13:10:43 iPhone Other[91] <Notice>: front app: com.apple.AppStore"),
            None
        );
    }
}
