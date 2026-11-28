// SPDX-License-Identifier: GPL-3.0-only

//! The explorer on the session bus. One process holds three names:
//!
//! - `dev.troy.Cabin.Files`: a second `cabin-files` hands its folders to
//!   the first and leaves, so windows open at once from a warm process;
//! - `org.freedesktop.FileManager1`: "Show in folder" from other apps
//!   (and cabin-capture's notifications);
//! - `org.freedesktop.impl.portal.desktop.cabin`: the Open and Save dialogs
//!   apps get through xdg-desktop-portal (FileChooser), drawn as explorer
//!   windows. Each call waits for its window's answer.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use cosmic::iced::{Subscription, stream};
use futures::{SinkExt, StreamExt};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::fs;

pub const NAME: &str = "dev.troy.Cabin.Files";
pub const PATH: &str = "/dev/troy/Cabin/Files";
const FILE_MANAGER: &str = "org.freedesktop.FileManager1";
const FILE_MANAGER_PATH: &str = "/org/freedesktop/FileManager1";
const PORTAL: &str = "org.freedesktop.impl.portal.desktop.cabin";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

/// What's asked of the explorer.
#[derive(Clone, Debug)]
pub enum Request {
    /// Windows on these folders (home if none).
    Open(Vec<PathBuf>),
    /// These files, selected in their folders.
    Show(Vec<PathBuf>),
    /// An Open or Save dialog.
    Choose(Choice),
    /// The app gave up on a dialog.
    Withdraw(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Open { multiple: bool, directory: bool },
    /// One file, named in the dialog.
    Save { name: String },
    /// Several files the app names, into one chosen folder.
    SaveFiles { names: Vec<String> },
}

/// A file type filter: its name and its patterns, (0, glob) or (1, mime).
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub name: String,
    pub patterns: Vec<(u32, String)>,
}

impl Filter {
    /// Whether a file passes (folders always do).
    pub fn passes(&self, entry: &fs::Entry) -> bool {
        if entry.dir {
            return true;
        }
        let lower = entry.name.to_lowercase();
        let chars: Vec<char> = lower.chars().collect();
        let lineage = super::mime::lineage(entry.mime);
        self.patterns.iter().any(|(kind, pattern)| match kind {
            0 => super::mime::glob(&pattern.to_lowercase(), &chars),
            _ => {
                let pattern = pattern.to_lowercase();
                match pattern.strip_suffix("/*") {
                    Some(top) => lineage.iter().any(|m| m.split('/').next() == Some(top)),
                    None => lineage.iter().any(|m| *m == pattern),
                }
            }
        })
    }
}

/// A dialog as the app asked for it.
#[derive(Clone, Debug)]
pub struct Choice {
    pub id: u64,
    pub title: String,
    pub mode: Mode,
    pub accept: Option<String>,
    pub filters: Vec<Filter>,
    pub filter: Option<usize>,
    pub folder: Option<PathBuf>,
}

/// The dialog's answer.
#[derive(Debug)]
pub enum Answer {
    Chosen { files: Vec<PathBuf>, filter: Option<Filter> },
    Cancelled,
}

static NEXT: AtomicU64 = AtomicU64::new(1);
static WAITING: Mutex<Option<HashMap<u64, tokio::sync::oneshot::Sender<Answer>>>> = Mutex::new(None);

/// A request of the explorer's own (a dialog's Change… folder): its id for
/// a `Choice`, and where its answer comes.
pub fn own_request() -> (u64, tokio::sync::oneshot::Receiver<Answer>) {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (sender, receiver) = tokio::sync::oneshot::channel();
    if let Ok(mut waiting) = WAITING.lock() {
        waiting.get_or_insert_default().insert(id, sender);
    }
    (id, receiver)
}

/// Tells the app what was chosen (once; later answers are dropped).
pub fn answer(id: u64, answer: Answer) {
    let sender = WAITING
        .lock()
        .ok()
        .and_then(|mut w| w.get_or_insert_default().remove(&id));
    if let Some(sender) = sender {
        let _ = sender.send(answer);
    }
}

struct Explorer {
    requests: futures::channel::mpsc::UnboundedSender<Request>,
}

impl Explorer {
    fn send(&self, request: Request) -> zbus::fdo::Result<()> {
        self.requests
            .unbounded_send(request)
            .map_err(|_| zbus::fdo::Error::Failed("the explorer is stopping".to_owned()))
    }
}

fn paths(uris: &[String]) -> Vec<PathBuf> {
    uris.iter()
        .filter_map(|u| {
            let path = fs::uri_path(u)?;
            Some(std::path::absolute(&path).unwrap_or(path))
        })
        .collect()
}

#[zbus::interface(name = "dev.troy.Cabin.Files")]
impl Explorer {
    /// Windows on these folders (paths or file:// URIs), an archive gone
    /// into, a disk image mounted (what `cabin-files %U` gets from
    /// xdg-open); any other file's folder with it selected.
    fn open(&self, uris: Vec<String>) -> zbus::fdo::Result<()> {
        let (dirs, files): (Vec<PathBuf>, Vec<PathBuf>) = paths(&uris).into_iter().partition(|p| {
            p.is_dir()
                || (p.is_file()
                    && (super::archive::Format::of(p).is_some()
                        || super::mount::Kind::of(p).is_some_and(super::mount::Kind::mounts_on_open)))
        });
        if !files.is_empty() {
            self.send(Request::Show(files))?;
        }
        if !dirs.is_empty() || uris.is_empty() {
            self.send(Request::Open(dirs))?;
        }
        Ok(())
    }
}

struct FileManager {
    explorer: Explorer,
}

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl FileManager {
    fn show_folders(&self, uris: Vec<String>, _startup_id: String) -> zbus::fdo::Result<()> {
        self.explorer.send(Request::Open(paths(&uris)))
    }

    fn show_items(&self, uris: Vec<String>, _startup_id: String) -> zbus::fdo::Result<()> {
        self.explorer.send(Request::Show(paths(&uris)))
    }

    /// No properties window: the item, shown.
    fn show_item_properties(&self, uris: Vec<String>, _startup_id: String) -> zbus::fdo::Result<()> {
        self.explorer.send(Request::Show(paths(&uris)))
    }
}

struct Chooser {
    explorer: Explorer,
}

/// A portal call's request object: the app may close the dialog with it.
struct Pending {
    id: u64,
    requests: futures::channel::mpsc::UnboundedSender<Request>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl Pending {
    fn close(&self) {
        let _ = self.requests.unbounded_send(Request::Withdraw(self.id));
        answer(self.id, Answer::Cancelled);
    }
}

type Filters = Vec<(String, Vec<(u32, String)>)>;

fn option<'a, T: TryFrom<Value<'a>>>(options: &'a HashMap<String, OwnedValue>, key: &str) -> Option<T> {
    options
        .get(key)
        .and_then(|v| Value::try_from(v).ok())
        .and_then(|v| T::try_from(v).ok())
}

/// A byte string path as the portal sends it, its NUL dropped.
fn bytes_path(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    (end > 0).then(|| PathBuf::from(std::ffi::OsString::from_vec(bytes[..end].to_vec())))
}

fn filters(options: &HashMap<String, OwnedValue>) -> (Vec<Filter>, Option<usize>) {
    let list: Vec<Filter> = option::<Filters>(options, "filters")
        .unwrap_or_default()
        .into_iter()
        .map(|(name, patterns)| Filter { name, patterns })
        .collect();
    let current = option::<(String, Vec<(u32, String)>)>(options, "current_filter").map(|(name, patterns)| Filter { name, patterns });
    match current {
        Some(current) => match list.iter().position(|f| *f == current) {
            Some(i) => (list, Some(i)),
            None => {
                let mut list = list;
                list.insert(0, current);
                (list, Some(0))
            }
        },
        None => {
            let first = (!list.is_empty()).then_some(0);
            (list, first)
        }
    }
}

/// The app's choices (check boxes, combo boxes) told back as they were
/// set: the dialog doesn't draw them.
fn choices(options: &HashMap<String, OwnedValue>) -> Vec<(String, String)> {
    option::<Vec<(String, String, Vec<(String, String)>, String)>>(options, "choices")
        .unwrap_or_default()
        .into_iter()
        .map(|(id, _, _, initial)| (id, initial))
        .collect()
}

impl Chooser {
    async fn ask(
        &self,
        handle: OwnedObjectPath,
        title: String,
        mode: Mode,
        options: HashMap<String, OwnedValue>,
        server: &zbus::ObjectServer,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let (id, receiver) = own_request();
        let _ = server
            .at(
                &handle,
                Pending {
                    id,
                    requests: self.explorer.requests.clone(),
                },
            )
            .await;
        let (filters, filter) = filters(&options);
        let choices = choices(&options);
        let folder = option::<Vec<u8>>(&options, "current_folder")
            .and_then(bytes_path)
            .or_else(|| {
                option::<Vec<u8>>(&options, "current_file")
                    .and_then(bytes_path)
                    .and_then(|f| f.parent().map(PathBuf::from))
            });
        let choice = Choice {
            id,
            title,
            mode,
            accept: option::<String>(&options, "accept_label").map(|l| l.replace('_', "")),
            filters,
            filter,
            folder,
        };
        let asked = self.explorer.send(Request::Choose(choice));
        let answer = match asked {
            Ok(()) => receiver.await.unwrap_or(Answer::Cancelled),
            Err(_) => Answer::Cancelled,
        };
        let _ = server.remove::<Pending, _>(&handle).await;
        let mut results: HashMap<String, OwnedValue> = HashMap::new();
        match answer {
            Answer::Cancelled => (1, results),
            Answer::Chosen { files, filter } => {
                let uris: Vec<String> = files.iter().map(|f| fs::file_uri(f)).collect();
                let put = |results: &mut HashMap<String, OwnedValue>, key: &str, value: Value<'_>| {
                    if let Ok(value) = value.try_to_owned() {
                        results.insert(key.to_owned(), value);
                    }
                };
                put(&mut results, "uris", Value::from(uris));
                put(&mut results, "choices", Value::from(choices));
                put(&mut results, "writable", Value::from(true));
                if let Some(filter) = filter {
                    put(&mut results, "current_filter", Value::from((filter.name, filter.patterns)));
                }
                (0, results)
            }
        }
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl Chooser {
    async fn open_file(
        &self,
        handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let mode = Mode::Open {
            multiple: option::<bool>(&options, "multiple").unwrap_or(false),
            directory: option::<bool>(&options, "directory").unwrap_or(false),
        };
        self.ask(handle, title, mode, options, server).await
    }

    async fn save_file(
        &self,
        handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let name = option::<String>(&options, "current_name")
            .or_else(|| {
                option::<Vec<u8>>(&options, "current_file")
                    .and_then(bytes_path)
                    .and_then(|f| Some(f.file_name()?.to_string_lossy().into_owned()))
            })
            .unwrap_or_default();
        self.ask(handle, title, Mode::Save { name }, options, server).await
    }

    async fn save_files(
        &self,
        handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let names = option::<Vec<Vec<u8>>>(&options, "files")
            .unwrap_or_default()
            .into_iter()
            .filter_map(bytes_path)
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        self.ask(handle, title, Mode::SaveFiles { names }, options, server).await
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        4
    }
}

/// The names taken and the calls passed on. Losing our own name is
/// fatal: another explorer is running and has the windows.
pub fn serve() -> Subscription<Request> {
    Subscription::run(|| {
        stream::channel(32, |mut output: futures::channel::mpsc::Sender<Request>| async move {
            let (requests, mut incoming) = futures::channel::mpsc::unbounded();
            let explorer = || Explorer {
                requests: requests.clone(),
            };
            let built = async {
                zbus::connection::Builder::session()?
                    .serve_at(PATH, explorer())?
                    .serve_at(FILE_MANAGER_PATH, FileManager { explorer: explorer() })?
                    .serve_at(PORTAL_PATH, Chooser { explorer: explorer() })?
                    .name(zbus::names::WellKnownName::try_from(NAME)?)?
                    .build()
                    .await
            };
            match built.await {
                Ok(connection) => {
                    for name in [FILE_MANAGER, PORTAL] {
                        let flags = zbus::fdo::RequestNameFlags::ReplaceExisting
                            | zbus::fdo::RequestNameFlags::AllowReplacement;
                        if let Err(err) = connection.request_name_with_flags(name, flags).await {
                            tracing::warn!("files: cannot take {name}: {err}");
                        }
                    }
                    // Kept for the program's life: dropping it drops the names.
                    Box::leak(Box::new(connection));
                }
                Err(err) => {
                    tracing::error!("files: cannot take {NAME} (another explorer running?): {err}");
                    std::process::exit(1);
                }
            }
            while let Some(request) = incoming.next().await {
                if output.send(request).await.is_err() {
                    return;
                }
            }
            futures::future::pending().await
        })
    })
}

#[zbus::proxy(interface = "dev.troy.Cabin.Files", default_service = "dev.troy.Cabin.Files", default_path = "/dev/troy/Cabin/Files")]
pub trait Running {
    fn open(&self, uris: &[String]) -> zbus::Result<()>;
}

/// Hands these to the explorer already running (or that the bus starts),
/// if there is one: true when it took them.
pub fn hand_to_running(uris: &[String], start: bool) -> bool {
    let handed = || -> zbus::Result<bool> {
        let connection = zbus::blocking::Connection::session()?;
        let bus = zbus::blocking::fdo::DBusProxy::new(&connection)?;
        let name = zbus::names::BusName::try_from(NAME)?;
        let running = bus.name_has_owner(name.clone())?;
        let startable = start
            && bus
                .list_activatable_names()?
                .iter()
                .any(|n| n.as_str() == NAME);
        if !running && !startable {
            return Ok(false);
        }
        RunningProxyBlocking::new(&connection)?.open(uris)?;
        Ok(true)
    };
    handed().unwrap_or_else(|err| {
        tracing::warn!("files: cannot reach a running explorer: {err}");
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_pick_by_glob_and_type() {
        let entry = |name: &str, mime: &'static str| fs::Entry {
            name: name.into(),
            path: PathBuf::from(name),
            dir: false,
            link: false,
            hidden: false,
            size: 0,
            modified: None,
            mime,
            dev: 0,
            trashed: None,
        };
        let pictures = Filter {
            name: "Images".into(),
            patterns: vec![(1, "image/*".into()), (0, "*.RAW".into())],
        };
        assert!(pictures.passes(&entry("a.png", "image/png")));
        assert!(pictures.passes(&entry("b.raw", "application/octet-stream")));
        assert!(!pictures.passes(&entry("c.txt", "text/plain")));
        let text = Filter {
            name: "Text".into(),
            patterns: vec![(1, "text/plain".into())],
        };
        assert!(text.passes(&entry("main.rs", "text/rust")));
        assert_eq!(
            bytes_path(b"/home/t/Downloads\0".to_vec()),
            Some(PathBuf::from("/home/t/Downloads"))
        );
    }
}
