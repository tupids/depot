// SPDX-License-Identifier: GPL-3.0-only

//! Notifications: cabind is the session's `org.freedesktop.Notifications`.
//!
//! Apps' notifications come in here and go to the date menu's list (kept
//! across runs) and the popups under the bar; their actions and closings
//! go back to the apps as the spec's signals. cosmic-notifications still
//! runs (cosmic-session restarts the panel whenever it exits), patched to
//! leave the name to us.

use std::{collections::HashMap, sync::OnceLock, time::SystemTime};

use zbus::zvariant::{OwnedValue, Value};

use crate::bus::Request;

pub const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Notification {
    pub id: u32,
    pub app: String,
    /// An icon name, or a path.
    pub icon: String,
    /// A picture that came with it: a sender's face, a screenshot.
    #[serde(default)]
    pub image: Option<String>,
    pub summary: String,
    pub body: String,
    /// Pairs of action key and label.
    pub actions: Vec<(String, String)>,
    pub time: SystemTime,
    /// From before cabind started: its app has likely let go of it.
    #[serde(default)]
    pub restored: bool,
    /// 0 low, 1 normal, 2 critical.
    #[serde(default = "normal")]
    pub urgency: u8,
    /// How long its popup stays, in ms, as the app asked: -1 for our
    /// choice, 0 for until it's dealt with.
    #[serde(default)]
    pub expire_timeout: i32,
}

pub const CRITICAL: u8 = 2;

fn normal() -> u8 {
    1
}

fn history_file() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state"))
        })?;
    Some(dir.join(crate::APP_ID).join("notifications.json"))
}

/// The notifications kept from the last run.
pub fn load() -> Vec<Notification> {
    let Some(file) = history_file() else {
        return Vec::new();
    };
    let Ok(data) = std::fs::read(file) else {
        return Vec::new();
    };
    let mut notifications: Vec<Notification> = serde_json::from_slice(&data).unwrap_or_default();
    for notification in &mut notifications {
        notification.restored = true;
        notification.actions.clear();
    }
    notifications
}

pub fn save(notifications: &[Notification]) {
    let Some(file) = history_file() else {
        return;
    };
    let result = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            let data = serde_json::to_vec(notifications).map_err(std::io::Error::other)?;
            std::fs::write(&file, data)
        });
    if let Err(err) = result {
        tracing::warn!("cannot keep the notifications: {err}");
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    New(Notification),
    /// Gone: closed by its app.
    Closed(u32),
}

/// `NotificationClosed`'s reasons: the user dismissed it (or took an
/// action), or its app closed it.
const DISMISSED: u32 = 2;
const CLOSED_BY_CALL: u32 = 3;

/// The connection the server is on, for the signals sent from elsewhere.
static CONNECTION: OnceLock<zbus::Connection> = OnceLock::new();

struct Server {
    requests: futures::channel::mpsc::UnboundedSender<Request>,
    /// The id the next notification gets.
    next: u32,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<&'static str> {
        vec!["actions", "body", "body-markup", "icon-static", "persistence"]
    }

    #[zbus(out_args("name", "vendor", "version", "spec_version"))]
    fn get_server_information(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        ("cabin", "troy", env!("CARGO_PKG_VERSION"), "1.2")
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            self.next = self.next.wrapping_add(1).max(1);
            self.next
        };
        let notification = notification(
            id,
            app_name,
            &app_icon,
            summary,
            &body,
            &actions,
            &hints,
            expire_timeout,
        );
        _ = self
            .requests
            .unbounded_send(Request::Notified(Box::new(notification)));
        id
    }

    async fn close_notification(
        &self,
        #[zbus(signal_emitter)] emitter: zbus::object_server::SignalEmitter<'_>,
        id: u32,
    ) {
        _ = self.requests.unbounded_send(Request::NotificationClosed(id));
        _ = Self::notification_closed(&emitter, id, CLOSED_BY_CALL).await;
    }

    #[zbus(signal)]
    async fn notification_closed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;

    /// Sent just before `ActionInvoked`: the app's window may take the focus.
    #[zbus(signal)]
    async fn activation_token(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        id: u32,
        activation_token: &str,
    ) -> zbus::Result<()>;
}

/// The server put on cabind's connection, and the name asked for. While
/// someone else holds it (cosmic-notifications before its patch) we wait in
/// line for it.
pub async fn serve(
    connection: &zbus::Connection,
    requests: futures::channel::mpsc::UnboundedSender<Request>,
) {
    // Past the kept ones' ids, so a new one is never taken for an old one.
    let next = load().iter().map(|n| n.id).max().unwrap_or(0);
    if let Err(err) = connection
        .object_server()
        .at(PATH, Server { requests, next })
        .await
    {
        tracing::warn!("cannot serve notifications: {err}");
        return;
    }
    _ = CONNECTION.set(connection.clone());
    // Not DoNotQueue: in line if taken.
    match connection
        .request_name_with_flags(NAME, zbus::fdo::RequestNameFlags::ReplaceExisting.into())
        .await
    {
        Ok(zbus::fdo::RequestNameReply::InQueue) => {
            tracing::warn!("{NAME} is taken (by cosmic-notifications?): waiting for it");
        }
        Ok(_) => {}
        Err(err) => tracing::warn!("cannot take {NAME}: {err}"),
    }
}

fn emitter() -> Option<zbus::object_server::SignalEmitter<'static>> {
    zbus::object_server::SignalEmitter::new(CONNECTION.get()?, PATH).ok()
}

/// What an app sent, as the list keeps it.
#[allow(clippy::too_many_arguments)]
fn notification(
    id: u32,
    app: String,
    app_icon: &str,
    summary: String,
    body: &str,
    actions: &[String],
    hints: &HashMap<String, OwnedValue>,
    expire_timeout: i32,
) -> Notification {
    let hint = |key: &str| match hints.get(key).map(|v| &**v) {
        Some(Value::Str(value)) => Some(value.to_string()),
        _ => None,
    };
    Notification {
        id,
        app,
        icon: icon_for(hint("desktop-entry").as_deref(), app_icon, None),
        image: hint("image-path")
            .map(|p| p.strip_prefix("file://").unwrap_or(&p).to_owned())
            .filter(|p| std::path::Path::new(p).exists()),
        summary,
        body: plain(body),
        actions: actions
            .chunks(2)
            .filter_map(|pair| match pair {
                [key, label] => Some((key.clone(), label.clone())),
                _ => None,
            })
            .collect(),
        time: SystemTime::now(),
        restored: false,
        urgency: match hints.get("urgency").map(|v| &**v) {
            Some(Value::U8(urgency)) => *urgency,
            _ => normal(),
        },
        expire_timeout,
    }
}

/// Markup stripped, entities unescaped, whitespace settled.
fn plain(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut in_tag = false;
    for c in body.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

/// The icon to show: the app's own by its desktop entry where given, else
/// what the notification brought.
fn icon_for(desktop_entry: Option<&str>, app_icon: &str, image: Option<&str>) -> String {
    if let Some(entry) = desktop_entry.filter(|e| !e.is_empty()) {
        return entry.trim_end_matches(".desktop").to_owned();
    }
    [Some(app_icon), image]
        .into_iter()
        .flatten()
        .map(|icon| icon.strip_prefix("file://").unwrap_or(icon))
        .find(|icon| {
            !icon.is_empty() && (!icon.starts_with('/') || std::path::Path::new(icon).exists())
        })
        .unwrap_or("preferences-system-notifications-symbolic")
        .to_owned()
}

/// An action of a notification taken: its app may take the focus, hears
/// which, and the notification is done with.
pub async fn invoke(id: u32, action: String, app: String) {
    let Some(emitter) = emitter() else {
        return;
    };
    if let Some(token) = super::toplevels::activation_token(app).await {
        _ = Server::activation_token(&emitter, id, &token).await;
    }
    if let Err(err) = Server::action_invoked(&emitter, id, &action).await {
        tracing::warn!("cannot invoke the action: {err}");
    }
    _ = Server::notification_closed(&emitter, id, DISMISSED).await;
}

/// Notifications dismissed here: their apps are told.
pub async fn dismiss(ids: Vec<u32>) {
    let Some(emitter) = emitter() else {
        return;
    };
    for id in ids {
        _ = Server::notification_closed(&emitter, id, DISMISSED).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text() {
        assert_eq!(plain("<b>Hi</b> &amp; bye "), "Hi & bye");
        assert_eq!(plain("a <a href=\"x\">link</a>"), "a link");
    }

    #[test]
    fn reads_what_an_app_sent() {
        let hints = HashMap::from([
            ("urgency".to_owned(), OwnedValue::from(2u8)),
            (
                "desktop-entry".to_owned(),
                OwnedValue::try_from(Value::from("firefox.desktop")).unwrap(),
            ),
        ]);
        let actions = ["default", "Open", "later"].map(str::to_owned);
        let n = notification(7, "Firefox".into(), "", "Hi".into(), "<b>x</b>", &actions, &hints, -1);
        assert_eq!((n.id, n.urgency, n.icon.as_str()), (7, CRITICAL, "firefox"));
        assert_eq!(n.body, "x");
        // The odd one out (a key with no label) is dropped.
        assert_eq!(n.actions, vec![("default".to_owned(), "Open".to_owned())]);
        let plain = notification(8, "a".into(), "", "".into(), "", &[], &HashMap::new(), 0);
        assert_eq!(plain.urgency, 1);
    }
}
