// SPDX-License-Identifier: GPL-3.0-only

//! Properties: a window of its own for a file, a folder or a drive, kept
//! open beside the explorer (to set two side by side, or to watch a
//! folder's size finish counting). The name, what it is and where, its
//! size (a folder's counted as it goes), who may do what, which app opens
//! its kind, its SHA-256; for a drive its room, filesystem and device,
//! and Eject and Format.

use std::{
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant, SystemTime},
};

use cosmic::{
    Task,
    iced::{Size, window},
    widget,
};

use super::{APP_ID, Files, Listing, Message, OpenEdit, OpenForm, T, archive, fs, mime, mount, msg, none, ops};
use crate::backend::apps::App;

/// One Properties window.
pub struct Props {
    pub path: PathBuf,
    /// A drive's (by where it's mounted), not a file's or folder's.
    pub drive: bool,
    /// The name as typed (a drive's label); applied on Enter.
    pub name: String,
    /// What went wrong last, or what was done, under it all.
    pub note: Option<String>,
    pub facts: Option<Facts>,
    /// A folder's contents counted so far, or an archive's.
    pub tally: Option<Tally>,
    pub checksum: Checksum,
    /// The apps that open its kind, and which of them is the default.
    pub apps: Vec<App>,
    pub default: Option<usize>,
    /// Other… pressed: the whole Open With choice, in place; its search.
    pub choosing: Option<OpenForm>,
    pub choose_id: widget::Id,
    pub info: Option<Result<mount::DriveInfo, String>>,
    /// The drive's free and total bytes.
    pub room: Option<(u64, u64)>,
    /// Format asked: the filesystems to pick from, the one picked, the label.
    pub format: Option<FormatForm>,
    /// "Apply to everything inside" asked: how many that is (once counted).
    pub apply_inside: Option<Option<u64>>,
    /// The counting, given up with the window.
    counting: Listing,
}

/// What a file or folder is, read when the window opens and after a change.
#[derive(Clone, Debug)]
pub struct Facts {
    pub mime: &'static str,
    pub dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
    pub mode: u32,
    pub owner: String,
    pub group: String,
    /// Owned by whoever runs this: its permissions can be changed.
    pub mine: bool,
    /// Its filesystem can be written: its permissions can be changed.
    pub writable: bool,
    /// Its folder can be written: it can be renamed.
    pub renamable: bool,
}

/// A folder's contents as counted so far (or an archive's, all at once).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub done: bool,
    /// An archive's: what it holds, unpacked.
    pub inside_archive: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Checksum {
    NotYet,
    Computing,
    Done(String),
    Failed(String),
}

pub struct FormatForm {
    pub kinds: Vec<(&'static str, &'static str)>,
    pub kind: usize,
    pub label: String,
    pub working: bool,
}

/// Who a permission is for: the owner, the group, everyone else.
pub const CLASSES: [&str; 3] = ["Owner", "Group", "Everyone else"];
/// What each may do, as offered.
pub const ACCESS: [&str; 3] = ["Read and write", "Read only", "None"];

#[derive(Clone, Debug)]
pub enum PropsMsg {
    Name(String),
    Rename,
    /// A class (by its place in `CLASSES`) given an access (in `ACCESS`).
    Access(usize, usize),
    Runnable(bool),
    ApplyInside,
    ApplyInsideCounted(u64),
    ApplyInsideGo,
    ApplyInsideCancel,
    Applied(Result<u64, String>),
    OpenWith(usize),
    /// Open with's Other…: any app or a command made the default.
    ChooseOther,
    Chooser(OpenEdit),
    ChooseNow(String),
    ChooseDone(bool),
    Compute,
    Summed(Result<String, String>),
    CopySum,
    Tally(Tally),
    Info(Result<mount::DriveInfo, String>),
    Eject,
    Ejected(Result<(), String>),
    Format,
    Formats(Vec<(&'static str, &'static str)>),
    FormatKind(usize),
    FormatLabel(String),
    FormatGo,
    FormatCancel,
    Formatted(Result<PathBuf, String>),
}

/// The bits an access stands for: a file's (read, write) or a folder's
/// (read, write, go in).
fn bits(access: usize, dir: bool) -> u32 {
    match (access, dir) {
        (0, false) => 0o6,
        (1, false) => 0o4,
        (0, true) => 0o7,
        (1, true) => 0o5,
        _ => 0,
    }
}

/// Which access a class's bits are nearest.
pub fn access_of(mode: u32, class: usize, dir: bool) -> usize {
    let shift = 6 - 3 * class as u32;
    let b = (mode >> shift) & 0o7;
    match (b & 0o4 != 0, b & 0o2 != 0, dir) {
        (true, true, false) => 0,
        (true, true, true) if b & 0o1 != 0 => 0,
        (true, _, _) => 1,
        _ => 2,
    }
}

/// A mode with one class's access set. A file keeps its own execute bit
/// for the class unless it can no longer read.
fn with_access(mode: u32, class: usize, access: usize, dir: bool) -> u32 {
    let shift = 6 - 3 * class as u32;
    let old = (mode >> shift) & 0o7;
    let mut new = bits(access, dir);
    if !dir && new & 0o4 != 0 {
        new |= old & 0o1;
    }
    (mode & !(0o7 << shift)) | (new << shift)
}

fn user_name(uid: u32) -> String {
    // SAFETY: getpwuid's record is read at once, on this thread alone.
    unsafe {
        let pw = libc::getpwuid(uid);
        if pw.is_null() {
            uid.to_string()
        } else {
            std::ffi::CStr::from_ptr((*pw).pw_name).to_string_lossy().into_owned()
        }
    }
}

fn group_name(gid: u32) -> String {
    // SAFETY: as for user_name.
    unsafe {
        let gr = libc::getgrgid(gid);
        if gr.is_null() {
            gid.to_string()
        } else {
            std::ffi::CStr::from_ptr((*gr).gr_name).to_string_lossy().into_owned()
        }
    }
}

fn facts(path: &Path) -> Option<Facts> {
    let meta = std::fs::metadata(path).ok()?;
    let dir = meta.is_dir();
    Some(Facts {
        mime: if dir { mime::DIRECTORY } else { mime::detect(path) },
        dir,
        size: meta.len(),
        modified: meta.modified().ok(),
        created: meta.created().ok(),
        mode: meta.mode() & 0o7777,
        owner: user_name(meta.uid()),
        group: group_name(meta.gid()),
        // SAFETY: geteuid can't fail.
        mine: meta.uid() == unsafe { libc::geteuid() } || unsafe { libc::geteuid() } == 0,
        writable: !fs::read_only(path),
        renamable: path.parent().is_some_and(fs::writable),
    })
}

/// A folder's files, folders and bytes, told as they're counted (every
/// tenth of a second), until `stop`. Links aren't followed.
fn count(dir: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(Tally)) -> Tally {
    let mut tally = Tally::default();
    let mut told = Instant::now();
    let mut pending = vec![dir.to_owned()];
    while let Some(dir) = pending.pop() {
        if stop.load(Relaxed) {
            return tally;
        }
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                tally.folders += 1;
                pending.push(entry.path());
            } else {
                tally.files += 1;
                tally.bytes += meta.len();
            }
        }
        if told.elapsed() > Duration::from_millis(100) {
            told = Instant::now();
            tell(tally);
        }
    }
    tally.done = true;
    tally
}

/// The folder's own access given to everything under it: folders as they
/// are, files with the read and write of it (each keeping its execute
/// bits). Links are left be; what's done, counted.
fn apply_inside(dir: &Path, mode: u32) -> Result<u64, String> {
    let mut done = 0;
    let mut failed = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_symlink() {
                continue;
            }
            let is_dir = meta.is_dir();
            let mut new = meta.mode() & 0o7777;
            for class in 0..3 {
                new = with_access(new, class, access_of(mode, class, true), is_dir);
            }
            match std::fs::set_permissions(&path, std::fs::Permissions::from_mode(new)) {
                Ok(()) => done += 1,
                Err(err) => failed.push(format!("{}: {err}", ops::name(&path))),
            }
            if is_dir {
                pending.push(path);
            }
        }
    }
    match failed.as_slice() {
        [] => Ok(done),
        [one] => Err(one.clone()),
        many => Err(format!("{} couldn't be changed, “{}” first", many.len(), many[0])),
    }
}

fn sha256(path: &Path) -> Result<String, String> {
    use sha2::Digest;
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

impl Files {
    /// A Properties window for a file or folder, or (`drive`) the drive mounted there.
    pub(super) fn open_props(&mut self, path: PathBuf, drive: bool) -> T {
        let (id, opened) = window::open(window::Settings {
            size: Size::new(440.0, if drive { 470.0 } else { 660.0 }),
            min_size: Some(Size::new(360.0, 360.0)),
            decorations: false,
            transparent: true,
            blur: true,
            resizable: true,
            resize_border: 8,
            exit_on_close_request: true,
            platform_specific: window::settings::PlatformSpecific {
                application_id: APP_ID.to_owned(),
                ..Default::default()
            },
            ..Default::default()
        });
        let facts = facts(&path);
        let mime = facts.as_ref().map_or(mime::UNKNOWN, |f| f.mime);
        let apps = if facts.as_ref().is_some_and(|f| !f.dir) && !drive { mime::apps_for(mime) } else { Vec::new() };
        let default = mime::default_app(mime).and_then(|d| apps.iter().position(|a| a.id == d.id));
        let props = Props {
            name: if drive { String::new() } else { ops::name(&path) },
            path: path.clone(),
            drive,
            note: None,
            facts,
            tally: None,
            checksum: Checksum::NotYet,
            apps,
            default,
            choosing: None,
            choose_id: widget::Id::unique(),
            info: None,
            room: fs::room(&path),
            format: None,
            apply_inside: None,
            counting: Listing(Arc::new(AtomicBool::new(false))),
        };
        let stop = props.counting.0.clone();
        let dir = props.facts.as_ref().is_some_and(|f| f.dir);
        self.props.insert(id, props);
        let mut tasks = vec![opened.map(|_| msg(Message::Nothing))];
        if drive {
            let at = path.clone();
            tasks.push(
                Task::future(async move { Message::Props(id, PropsMsg::Info(mount::drive(&at).await)) }).map(msg),
            );
        } else if dir {
            // Counted on a thread of its own, told as it goes.
            let (tx, rx) = futures::channel::mpsc::unbounded();
            std::thread::spawn(move || {
                let last = count(&path, &stop, &mut |t| {
                    let _ = tx.unbounded_send(t);
                });
                let _ = tx.unbounded_send(last);
            });
            tasks.push(Task::run(rx, move |t| msg(Message::Props(id, PropsMsg::Tally(t)))));
        } else if archive::Format::of(&path).is_some() {
            tasks.push(
                Task::future(async move {
                    let tally = tokio::task::spawn_blocking(move || archive::summary(&path, &stop).ok())
                        .await
                        .ok()
                        .flatten()
                        .map(|(files, bytes)| Tally { files, folders: 0, bytes, done: true, inside_archive: true });
                    match tally {
                        Some(t) => Message::Props(id, PropsMsg::Tally(t)),
                        None => Message::Nothing,
                    }
                })
                .map(msg),
            );
        }
        Task::batch(tasks)
    }

    pub(super) fn props_msg(&mut self, id: window::Id, message: PropsMsg) -> T {
        let Some(props) = self.props.get_mut(&id) else {
            return none();
        };
        match message {
            PropsMsg::Name(name) => props.name = name,
            PropsMsg::Rename if props.drive => {
                let Some(Ok(info)) = props.info.clone().filter(|i| i.as_ref().is_ok_and(|i| !i.read_only)) else {
                    return none();
                };
                let label = props.name.trim().to_owned();
                return Task::future(async move {
                    let done = mount::relabel(&info, &label).await;
                    let path = info.mount.clone();
                    Message::Props(id, PropsMsg::Info(match done {
                        Ok(()) => mount::drive(&path).await,
                        Err(err) => Err(err),
                    }))
                })
                .map(msg);
            }
            PropsMsg::Rename if !props.facts.as_ref().is_some_and(|f| f.renamable) => {}
            PropsMsg::Rename => {
                let name = props.name.trim();
                let old = ops::name(&props.path);
                if name == old {
                    return none();
                }
                if name.is_empty() || name.contains('/') || name == "." || name == ".." {
                    props.note = Some("That name can't be used.".into());
                    return none();
                }
                let to = props.path.with_file_name(name);
                if std::fs::symlink_metadata(&to).is_ok() {
                    props.note = Some(format!("“{name}” is there already."));
                    return none();
                }
                match std::fs::rename(&props.path, &to) {
                    Ok(()) => {
                        props.note = None;
                        props.path = to;
                        return self.refresh_places();
                    }
                    Err(err) => props.note = Some(format!("Couldn't rename it: {err}")),
                }
            }
            PropsMsg::Access(class, access) => {
                if let Some(f) = &props.facts {
                    let mode = with_access(f.mode, class, access, f.dir);
                    match std::fs::set_permissions(&props.path, std::fs::Permissions::from_mode(mode)) {
                        Ok(()) => props.facts = facts(&props.path),
                        Err(err) => props.note = Some(format!("Couldn't change it: {err}")),
                    }
                }
            }
            PropsMsg::Runnable(on) => {
                if let Some(f) = &props.facts {
                    // Runnable by each who may read it, or by no one.
                    let readers = (f.mode & 0o444) >> 2;
                    let mode = if on { f.mode | readers } else { f.mode & !0o111 };
                    match std::fs::set_permissions(&props.path, std::fs::Permissions::from_mode(mode)) {
                        Ok(()) => props.facts = facts(&props.path),
                        Err(err) => props.note = Some(format!("Couldn't change it: {err}")),
                    }
                }
            }
            PropsMsg::ApplyInside => {
                // How many first, so the question can say.
                props.apply_inside = Some(None);
                let (dir, stop) = (props.path.clone(), props.counting.0.clone());
                return Task::future(async move {
                    let all = tokio::task::spawn_blocking(move || count(&dir, &stop, &mut |_| {})).await.unwrap_or_default();
                    Message::Props(id, PropsMsg::ApplyInsideCounted(all.files + all.folders))
                })
                .map(msg);
            }
            PropsMsg::ApplyInsideCounted(n) => {
                if props.apply_inside.is_some() {
                    props.apply_inside = Some(Some(n));
                }
            }
            PropsMsg::ApplyInsideCancel => props.apply_inside = None,
            PropsMsg::ApplyInsideGo => {
                props.apply_inside = None;
                let Some(mode) = props.facts.as_ref().map(|f| f.mode) else {
                    return none();
                };
                let dir = props.path.clone();
                props.note = Some("Applying…".into());
                return Task::future(async move {
                    let done = tokio::task::spawn_blocking(move || apply_inside(&dir, mode)).await.unwrap_or_else(|e| Err(e.to_string()));
                    Message::Props(id, PropsMsg::Applied(done))
                })
                .map(msg);
            }
            PropsMsg::Applied(done) => {
                props.note = Some(match done {
                    Ok(n) => format!("Applied to {} inside.", super::count(n as usize)),
                    Err(err) => format!("Not all of it: {err}"),
                });
            }
            PropsMsg::OpenWith(i) => {
                let Some(app) = props.apps.get(i) else {
                    return none();
                };
                let mime = props.facts.as_ref().map_or(mime::UNKNOWN, |f| f.mime);
                match mime::set_default(mime, &app.file) {
                    Ok(()) => {
                        props.default = Some(i);
                        props.note = Some(format!("{} opens every {} now.", app.name, mime::spoken(mime)));
                    }
                    Err(err) => props.note = Some(format!("Couldn't make it the default: {err}")),
                }
            }
            PropsMsg::ChooseOther => {
                props.choosing = Some(OpenForm::new(vec![props.path.clone()]));
                return widget::text_input::focus(props.choose_id.clone());
            }
            PropsMsg::Chooser(edit) => {
                if let Some(form) = props.choosing.as_mut() {
                    form.edit(edit);
                }
            }
            PropsMsg::ChooseNow(app) => {
                if let Some(form) = props.choosing.as_mut() {
                    form.edit(OpenEdit::Pick(app));
                }
                return self.props_msg(id, PropsMsg::ChooseDone(true));
            }
            PropsMsg::ChooseDone(false) => props.choosing = None,
            PropsMsg::ChooseDone(true) => {
                let Some(form) = props.choosing.take_if(|f| f.ready()) else {
                    return none();
                };
                let mime = props.facts.as_ref().map_or(mime::UNKNOWN, |f| f.mime);
                props.note = Some(match form.make_default() {
                    Ok(name) => format!("{name} opens every {} now.", mime::spoken(mime)),
                    Err(err) => format!("Couldn't make it the default: {err}"),
                });
                // What opens it now, the new default among them.
                props.apps = mime::apps_for(mime);
                props.default = mime::default_app(mime).and_then(|d| props.apps.iter().position(|a| a.id == d.id));
            }
            PropsMsg::Compute => {
                props.checksum = Checksum::Computing;
                let path = props.path.clone();
                return Task::future(async move {
                    let sum = tokio::task::spawn_blocking(move || sha256(&path)).await.unwrap_or_else(|e| Err(e.to_string()));
                    Message::Props(id, PropsMsg::Summed(sum))
                })
                .map(msg);
            }
            PropsMsg::Summed(sum) => {
                props.checksum = match sum {
                    Ok(hex) => Checksum::Done(hex),
                    Err(err) => Checksum::Failed(err),
                }
            }
            PropsMsg::CopySum => {
                if let Checksum::Done(hex) = &props.checksum {
                    return cosmic::iced::clipboard::write(hex.clone());
                }
            }
            PropsMsg::Tally(tally) => props.tally = Some(tally),
            PropsMsg::Info(info) => {
                if let Ok(info) = &info {
                    props.name = info.label.clone();
                    props.room = fs::room(&info.mount);
                }
                props.info = Some(info);
            }
            PropsMsg::Eject => {
                let Some(Ok(info)) = props.info.clone() else {
                    return none();
                };
                props.note = Some("Ejecting…".into());
                return Task::future(async move { Message::Props(id, PropsMsg::Ejected(mount::eject(&info).await)) }).map(msg);
            }
            PropsMsg::Ejected(Ok(())) => {
                // Put away: its window goes, and the explorer's lists are read again.
                return Task::batch([window::close(id), self.refresh_places(), Self::read_images()]);
            }
            PropsMsg::Ejected(Err(err)) => props.note = Some(format!("Couldn't eject it: {err}")),
            PropsMsg::Format => {
                let label = props.info.as_ref().and_then(|i| i.as_ref().ok()).map(|i| i.label.clone()).unwrap_or_default();
                props.format = Some(FormatForm { kinds: Vec::new(), kind: 0, label, working: false });
                return Task::future(async move { Message::Props(id, PropsMsg::Formats(mount::formats().await)) }).map(msg);
            }
            PropsMsg::Formats(kinds) => {
                if let Some(form) = &mut props.format {
                    form.kinds = kinds;
                }
            }
            PropsMsg::FormatKind(i) => {
                if let Some(form) = &mut props.format {
                    form.kind = i;
                }
            }
            PropsMsg::FormatLabel(label) => {
                if let Some(form) = &mut props.format {
                    form.label = label;
                }
            }
            PropsMsg::FormatCancel => props.format = None,
            PropsMsg::FormatGo => {
                let (Some(Ok(info)), Some(form)) = (props.info.clone(), props.format.as_mut()) else {
                    return none();
                };
                let Some(&(kind, _)) = form.kinds.get(form.kind) else {
                    return none();
                };
                if !info.formattable {
                    return none();
                }
                form.working = true;
                let label = form.label.trim().to_owned();
                return Task::future(async move { Message::Props(id, PropsMsg::Formatted(mount::format(&info, kind, &label).await)) })
                    .map(msg);
            }
            PropsMsg::Formatted(done) => {
                props.format = None;
                match done {
                    Ok(place) => {
                        props.path = place.clone();
                        props.note = Some("Formatted.".into());
                        return Task::batch([
                            Task::future(async move { Message::Props(id, PropsMsg::Info(mount::drive(&place).await)) }).map(msg),
                            self.refresh_places(),
                        ]);
                    }
                    Err(err) => props.note = Some(format!("Couldn't format it: {err}")),
                }
            }
        }
        none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_reads_and_sets_a_class() {
        // rw-r--r-- file: owner read and write, the others read only.
        assert_eq!([0, 1, 2].map(|c| access_of(0o644, c, false)), [0, 1, 1]);
        // A file's execute bit stays with what it may read, goes with "None".
        assert_eq!(with_access(0o755, 1, 0, false), 0o775);
        assert_eq!(with_access(0o755, 2, 2, false), 0o750);
        // A folder: read, write and go in, or read and go in.
        assert_eq!([0, 1, 2].map(|c| access_of(0o750, c, true)), [0, 1, 2]);
        assert_eq!(with_access(0o700, 2, 1, true), 0o705);
    }

    #[test]
    fn applying_inside_changes_all_but_links() {
        let dir = std::env::temp_dir().join(format!("cabin-props-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        std::fs::write(dir.join("sub/run.sh"), "#!/bin/sh").unwrap();
        std::fs::set_permissions(dir.join("sub/run.sh"), std::fs::Permissions::from_mode(0o700)).unwrap();
        let outside = std::env::temp_dir().join(format!("cabin-props-outside-{}", std::process::id()));
        std::fs::write(&outside, "x").unwrap();
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("link")).unwrap();
        // The folder's own: owner read and write, group read, others none.
        assert_eq!(apply_inside(&dir, 0o750).unwrap(), 3);
        let mode = |p: &Path| std::fs::metadata(p).unwrap().mode() & 0o777;
        assert_eq!(mode(&dir.join("a.txt")), 0o640);
        assert_eq!(mode(&dir.join("sub")), 0o750);
        // A script keeps its execute bit for those who had it and may still read it.
        assert_eq!(mode(&dir.join("sub/run.sh")), 0o740);
        // A link's target, outside, untouched.
        assert_eq!(mode(&outside), 0o600);
        let tally = count(&dir, &AtomicBool::new(false), &mut |_| {});
        assert_eq!((tally.files, tally.folders, tally.done), (3, 1, true));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&outside);
    }
}
