// SPDX-License-Identifier: GPL-3.0-only

//! What's done to files: copying and moving (with progress, stoppable),
//! the Trash as freedesktop.org's spec keeps it (the home one, and a
//! `.Trash-<uid>` at the top of other disks), deleting for good, and the
//! undoing of the last of these.
//!
//! Nothing is ever overwritten: a name already taken where things go gets
//! " (2)", " (3)"… ("Report (2).pdf"), or " (copy)" for a copy into its own
//! folder.

use std::{
    io::{Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

use super::{
    archive,
    fs::{self, Entry},
};

#[derive(Clone, Debug)]
pub enum Op {
    Copy(Vec<PathBuf>, PathBuf),
    Move(Vec<PathBuf>, PathBuf),
    Trash(Vec<PathBuf>),
    /// For good.
    Delete(Vec<PathBuf>),
    /// Items in a Trash's `files/` back where they were.
    Restore(Vec<PathBuf>),
    EmptyTrash,
    /// (where it was, where it is): back again (a move or rename undone).
    Return(Vec<(PathBuf, PathBuf)>),
    /// Items packed into a new archive at `to` (replacing what's there,
    /// once the new one is whole, if `replace`).
    Compress {
        items: Vec<PathBuf>,
        to: PathBuf,
        format: archive::Format,
        options: archive::Options,
        replace: bool,
    },
    /// All of an archive unpacked into `to`, in a new folder or loose (see
    /// `archive::unpack`); that folder shown once out (`show`), the archive
    /// to the Trash after (`trash`).
    Unpack {
        archive: PathBuf,
        to: PathBuf,
        folder: Option<String>,
        taken: archive::Taken,
        show: bool,
        trash: bool,
    },
    /// Members of an archive (paths inside) unpacked into a folder; to be
    /// opened once out (`open`, into the cache, an older copy replaced).
    Extract {
        archive: PathBuf,
        members: Vec<PathBuf>,
        to: PathBuf,
        open: bool,
    },
}

impl Op {
    /// What the status bar says while it runs.
    pub fn doing(&self) -> String {
        let n = |list: &[PathBuf]| match list {
            [one] => format!("“{}”", name(one)),
            many => format!("{} items", many.len()),
        };
        match self {
            Op::Copy(list, to) => format!("Copying {} to “{}”", n(list), name(to)),
            Op::Move(list, to) => format!("Moving {} to “{}”", n(list), name(to)),
            Op::Trash(list) => format!("Moving {} to the Trash", n(list)),
            Op::Delete(list) => format!("Deleting {}", n(list)),
            Op::Restore(list) => format!("Restoring {}", n(list)),
            Op::EmptyTrash => "Emptying the Trash".to_owned(),
            Op::Return(pairs) => format!("Putting back {} items", pairs.len()),
            Op::Compress { items, to, .. } => format!("Compressing {} into “{}”", n(items), name(to)),
            Op::Unpack { archive, .. } => format!("Extracting “{}”", name(archive)),
            Op::Extract { archive, members, open: true, .. } => format!("Opening {} from “{}”", n(members), name(archive)),
            Op::Extract { archive, members, .. } => format!("Extracting {} from “{}”", n(members), name(archive)),
        }
    }
}

pub fn name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// How far along it is.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub bytes: u64,
    pub total: u64,
}

/// How to take it back.
#[derive(Clone, Debug)]
pub enum Undo {
    /// Items now in a Trash, by their place there.
    Trashed(Vec<PathBuf>),
    /// (from, to): moved back.
    Moved(Vec<(PathBuf, PathBuf)>),
    /// Copies made, to the Trash.
    Copied(Vec<PathBuf>),
    /// (from, to): the old name back.
    Renamed(PathBuf, PathBuf),
    /// A new folder, to the Trash.
    Created(PathBuf),
}

impl Undo {
    pub fn op(&self) -> Op {
        match self {
            Undo::Trashed(list) => Op::Restore(list.clone()),
            Undo::Copied(list) => Op::Trash(list.clone()),
            Undo::Created(path) => Op::Trash(vec![path.clone()]),
            Undo::Moved(pairs) => Op::Return(pairs.clone()),
            Undo::Renamed(old, new) => Op::Return(vec![(old.clone(), new.clone())]),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Undo::Trashed(_) => "Undo Trash",
            Undo::Moved(_) => "Undo Move",
            Undo::Copied(_) => "Undo Copy",
            Undo::Renamed(..) => "Undo Rename",
            Undo::Created(_) => "Undo New Folder",
        }
    }
}

/// What came of it.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub undo: Option<Undo>,
    pub errors: Vec<String>,
    /// What it made, to select once listed (a paste's copies).
    pub made: Vec<PathBuf>,
}

/// Runs it to the end or until `stop`, telling `progress` as bytes go.
pub fn run(op: &Op, stop: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Outcome {
    let mut out = Outcome::default();
    match op {
        Op::Copy(sources, to) | Op::Move(sources, to) => {
            let moving = matches!(op, Op::Move(..));
            let total = sources.iter().map(|s| tally(s)).sum();
            let mut done = Progress { bytes: 0, total };
            let mut pairs = Vec::new();
            for source in sources {
                if stop.load(Relaxed) {
                    break;
                }
                if moving && source.parent() == Some(to.as_path()) {
                    continue;
                }
                if to.starts_with(source) {
                    out.errors.push(format!("“{}” can't go inside itself", name(source)));
                    continue;
                }
                let beside = source.parent() == Some(to.as_path());
                let target = free_name(&to.join(source.file_name().unwrap_or_default()), beside);
                let result = if moving {
                    move_one(source, &target, stop, &mut done, progress)
                } else {
                    copy_tree(source, &target, stop, &mut done, progress)
                };
                match result {
                    Ok(()) => {
                        out.made.push(target.clone());
                        pairs.push((source.clone(), target));
                    }
                    Err(err) => out.errors.push(format!("{}: {err}", name(source))),
                }
            }
            out.undo = if pairs.is_empty() {
                None
            } else if moving {
                Some(Undo::Moved(pairs))
            } else {
                Some(Undo::Copied(pairs.into_iter().map(|(_, t)| t).collect()))
            };
        }
        Op::Trash(list) => {
            let mut trashed = Vec::new();
            for path in list {
                match trash(path) {
                    Ok(place) => trashed.push(place),
                    Err(err) => out.errors.push(format!("{}: {err}", name(path))),
                }
            }
            if !trashed.is_empty() {
                out.undo = Some(Undo::Trashed(trashed));
            }
        }
        Op::Delete(list) => {
            for path in list {
                if stop.load(Relaxed) {
                    break;
                }
                if let Err(err) = remove(path) {
                    out.errors.push(format!("{}: {err}", name(path)));
                } else if let Some(info) = info_file(path) {
                    // Deleted out of a Trash: its record goes too.
                    let _ = std::fs::remove_file(info);
                }
            }
        }
        Op::Restore(list) => {
            for path in list {
                match restore(path) {
                    Ok(to) => out.made.push(to),
                    Err(err) => out.errors.push(format!("{}: {err}", name(path))),
                }
            }
        }
        Op::Return(pairs) => {
            let mut done = Progress::default();
            for (from, to) in pairs {
                let back = free_name(from, false);
                match move_one(to, &back, stop, &mut done, progress) {
                    Ok(()) => out.made.push(back),
                    Err(err) => out.errors.push(format!("{}: {err}", name(to))),
                }
            }
        }
        Op::Compress { items, to, format, options, replace } => match archive::create(items, to, *format, options, *replace, stop, progress) {
            Ok(()) => out.made.push(to.clone()),
            // Stopped: the part made is gone, and that's all there is to say.
            Err(_) if stop.load(Relaxed) => {}
            Err(err) => out.errors.push(format!("{}: {err}", name(to))),
        },
        Op::Extract { archive, members, to, open } => {
            if *open {
                // The cache is the user's alone; an older copy there goes.
                use std::os::unix::fs::DirBuilderExt;
                let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(to);
                for member in members {
                    let _ = std::fs::remove_file(to.join(member.file_name().unwrap_or_default()));
                }
            }
            match archive::extract(archive, members, to, archive::Taken::KeepBoth, stop, progress) {
                Ok(made) => {
                    // Unpacked to be looked at: never run, and read only, so
                    // no app saves changes to a copy that never reaches the archive.
                    for file in made.iter().filter(|_| *open) {
                        if let Ok(meta) = std::fs::symlink_metadata(file)
                            && meta.is_file()
                        {
                            let _ = std::fs::set_permissions(file, std::fs::Permissions::from_mode(meta.mode() & 0o444));
                        }
                    }
                    out.made = made;
                }
                Err(_) if stop.load(Relaxed) => {}
                Err(err) => out.errors.push(format!("{}: {err}", name(archive))),
            }
        }
        Op::Unpack { archive, to, folder, taken, trash: then_trash, .. } => {
            match archive::unpack(archive, to, folder.as_deref(), *taken, stop, progress) {
                Ok(made) => out.made = made,
                Err(_) if stop.load(Relaxed) => {}
                Err(err) => out.errors.push(format!("{}: {err}", name(archive))),
            }
            // Only once all of it is out: the archive to the Trash, which Undo brings back.
            if *then_trash && out.errors.is_empty() && !stop.load(Relaxed) {
                match trash(archive) {
                    Ok(place) => out.undo = Some(Undo::Trashed(vec![place])),
                    Err(err) => out.errors.push(format!("{}: {err}", name(archive))),
                }
            }
        }
        Op::EmptyTrash => {
            for trash in trashes() {
                for sub in ["files", "info"] {
                    for item in std::fs::read_dir(trash.join(sub)).into_iter().flatten().flatten() {
                        if let Err(err) = remove(&item.path()) {
                            out.errors.push(format!("{}: {err}", item.file_name().to_string_lossy()));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Bytes under a path, for the progress bar.
fn tally(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_dir() {
        std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| tally(&e.path()))
            .sum()
    } else {
        meta.len()
    }
}

/// `wanted` if no file has that name yet, else the first of "name (2).ext",
/// "name (3).ext"… free; a copy beside its original is "name (copy).ext".
pub fn free_name(wanted: &Path, copy: bool) -> PathBuf {
    free_name_by(wanted, copy, wanted.is_dir(), |p| std::fs::symlink_metadata(p).is_ok())
}

/// `free_name`, asking `taken` rather than the disk: a menu naming what a
/// choice will make, from the listing it's over.
pub fn free_name_by(wanted: &Path, copy: bool, dir: bool, taken: impl Fn(&Path) -> bool) -> PathBuf {
    if !taken(wanted) {
        return wanted.to_owned();
    }
    let parent = wanted.parent().unwrap_or(Path::new("/"));
    let full = name(wanted);
    // A folder's dots are part of its name; a file keeps its extension(s).
    let (stem, ext) = match full.find('.').filter(|&i| i > 0 && !dir) {
        Some(i) if full[i..].len() <= 8 => (full[..i].to_owned(), full[i..].to_owned()),
        _ => match full.rfind('.').filter(|&i| i > 0 && !dir) {
            Some(i) => (full[..i].to_owned(), full[i..].to_owned()),
            None => (full.clone(), String::new()),
        },
    };
    if copy {
        let candidate = parent.join(format!("{stem} (copy){ext}"));
        if !taken(&candidate) {
            return candidate;
        }
    }
    (2..)
        .map(|n| parent.join(format!("{stem} ({n}){ext}")))
        .find(|p| !taken(p))
        .unwrap_or_else(|| wanted.to_owned())
}

/// Rename in place, else (another disk) copy and remove.
fn move_one(
    from: &Path,
    to: &Path,
    stop: &AtomicBool,
    done: &mut Progress,
    progress: &mut dyn FnMut(Progress),
) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => {
            done.bytes += tally(to);
            progress(done.clone());
            Ok(())
        }
        Err(err) if err.raw_os_error() == Some(libc::EXDEV) => {
            copy_tree(from, to, stop, done, progress)?;
            if stop.load(Relaxed) {
                // Half copied: the copy goes, the original stays.
                let _ = remove(to);
                return Err(std::io::Error::other("stopped"));
            }
            remove(from)
        }
        Err(err) => Err(err),
    }
}

fn copy_tree(
    from: &Path,
    to: &Path,
    stop: &AtomicBool,
    done: &mut Progress,
    progress: &mut dyn FnMut(Progress),
) -> std::io::Result<()> {
    if stop.load(Relaxed) {
        return Err(std::io::Error::other("stopped"));
    }
    let meta = std::fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(from)?, to)?;
    } else if meta.is_dir() {
        std::fs::create_dir(to)?;
        for item in std::fs::read_dir(from)? {
            let item = item?;
            copy_tree(&item.path(), &to.join(item.file_name()), stop, done, progress)?;
        }
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(meta.mode()))?;
    } else {
        copy_file(from, to, &meta, stop, done, progress)?;
    }
    Ok(())
}

/// A file's bytes, its mode and its time: small ones in one go (the kernel
/// may share the blocks), big ones a chunk at a time so the bar moves and
/// Stop stops.
fn copy_file(
    from: &Path,
    to: &Path,
    meta: &std::fs::Metadata,
    stop: &AtomicBool,
    done: &mut Progress,
    progress: &mut dyn FnMut(Progress),
) -> std::io::Result<()> {
    const CHUNK: usize = 4 << 20;
    if meta.len() < 64 << 20 {
        std::fs::copy(from, to)?;
        done.bytes += meta.len();
    } else {
        let mut input = std::fs::File::open(from)?;
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)?;
        let mut buffer = vec![0u8; CHUNK];
        loop {
            if stop.load(Relaxed) {
                drop(output);
                let _ = std::fs::remove_file(to);
                return Err(std::io::Error::other("stopped"));
            }
            let read = input.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            output.write_all(&buffer[..read])?;
            done.bytes += read as u64;
            progress(done.clone());
        }
        std::fs::set_permissions(to, meta.permissions())?;
    }
    if let (Ok(file), Ok(time)) = (std::fs::File::options().write(true).open(to), meta.modified()) {
        let _ = file.set_modified(time);
    }
    progress(done.clone());
    Ok(())
}

/// Gone for good. A folder inside that forbids taking things out of it
/// (read-only, as some zips from Windows unpack) is made writable first if
/// it's the user's own: it's going anyway.
fn remove(path: &Path) -> std::io::Result<()> {
    if !std::fs::symlink_metadata(path)?.is_dir() {
        return std::fs::remove_file(path);
    }
    match std::fs::remove_dir_all(path) {
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            unlock(path);
            std::fs::remove_dir_all(path)
        }
        result => result,
    }
}

/// This folder and every one in it (links not followed) writable and
/// enterable by its owner, where that's the user.
fn unlock(dir: &Path) {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return;
    };
    if !meta.is_dir() || meta.uid() != uid() {
        return;
    }
    if meta.mode() & 0o700 != 0o700 {
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(meta.mode() | 0o700));
    }
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            unlock(&entry.path());
        }
    }
}

// ---- the Trash

fn uid() -> u32 {
    // SAFETY: getuid can't fail.
    unsafe { libc::getuid() }
}

pub fn home_trash() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| fs::home().join(".local/share"))
        .join("Trash")
}

/// The top of the filesystem a path is on: the last parent on its device.
fn top(path: &Path) -> Option<PathBuf> {
    let dev = std::fs::symlink_metadata(path).ok()?.dev();
    let mut top = path.to_owned();
    while let Some(parent) = top.parent() {
        if std::fs::metadata(parent).ok()?.dev() != dev {
            break;
        }
        top = parent.to_owned();
    }
    Some(top)
}

/// Where a path goes when trashed, and how its info file names it: the
/// home Trash with the full path, else its disk's own with the path from
/// the disk's top.
fn trash_for(path: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let home = home_trash();
    let _ = std::fs::create_dir_all(home.join("files"));
    let _ = std::fs::create_dir_all(home.join("info"));
    let dev = std::fs::symlink_metadata(path)?.dev();
    if std::fs::metadata(&home).is_ok_and(|m| m.dev() == dev) {
        return Ok((home, path.to_owned()));
    }
    let top = top(path).ok_or_else(|| std::io::Error::other("no top"))?;
    let relative = path.strip_prefix(&top).unwrap_or(path).to_owned();
    // An admin's sticky `.Trash`, else our own `.Trash-<uid>`.
    let shared = top.join(".Trash");
    if let Ok(meta) = std::fs::symlink_metadata(&shared)
        && meta.is_dir()
        && meta.mode() & 0o1000 != 0
    {
        let mine = shared.join(uid().to_string());
        if std::fs::create_dir_all(mine.join("files")).is_ok()
            && std::fs::create_dir_all(mine.join("info")).is_ok()
        {
            return Ok((mine, relative));
        }
    }
    let mine = top.join(format!(".Trash-{}", uid()));
    std::fs::create_dir_all(mine.join("files"))?;
    std::fs::create_dir_all(mine.join("info"))?;
    std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o700))?;
    Ok((mine, relative))
}

fn trashinfo_path(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::new();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Into the Trash: the info file first (claiming the name), then the item.
/// Returns its place in the Trash.
pub fn trash(path: &Path) -> std::io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let (trash, recorded) = trash_for(&path)?;
    let base = name(&path);
    let date = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
    for n in 1.. {
        let item = if n == 1 {
            base.clone()
        } else {
            format!("{base}.{n}")
        };
        let info = trash.join("info").join(format!("{item}.trashinfo"));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&info);
        let mut file = match file {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        };
        let place = trash.join("files").join(&item);
        if std::fs::symlink_metadata(&place).is_ok() {
            drop(file);
            let _ = std::fs::remove_file(&info);
            continue;
        }
        write!(
            file,
            "[Trash Info]\nPath={}\nDeletionDate={date}\n",
            trashinfo_path(&recorded)
        )?;
        drop(file);
        if let Err(err) = std::fs::rename(&path, &place) {
            let _ = std::fs::remove_file(&info);
            return Err(err);
        }
        return Ok(place);
    }
    unreachable!()
}

/// Every Trash there is: the home one, then the disks'.
pub fn trashes() -> Vec<PathBuf> {
    let mut found = vec![home_trash()];
    for (drive, _) in fs::drives().into_iter().skip(1) {
        for trash in [
            drive.path.join(format!(".Trash-{}", uid())),
            drive.path.join(".Trash").join(uid().to_string()),
        ] {
            if trash.join("files").is_dir() && !found.contains(&trash) {
                found.push(trash);
            }
        }
    }
    found
}

/// The info file of an item in a Trash's files/, if it is one.
fn info_file(item: &Path) -> Option<PathBuf> {
    let files = item.parent()?;
    if files.file_name()? != "files" {
        return None;
    }
    let info = files
        .parent()?
        .join("info")
        .join(format!("{}.trashinfo", name(item)));
    info.is_file().then_some(info)
}

/// Where an item in a Trash came from and when it went.
fn origin(item: &Path) -> Option<(PathBuf, String)> {
    use std::os::unix::ffi::OsStringExt;
    let text = std::fs::read_to_string(info_file(item)?).ok()?;
    let mut path = None;
    let mut date = String::new();
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("Path=") {
            path = Some(PathBuf::from(std::ffi::OsString::from_vec(fs::unescape(p))));
        } else if let Some(d) = line.strip_prefix("DeletionDate=") {
            date = d.to_owned();
        }
    }
    let path = path?;
    // Relative: from the top of the Trash's disk.
    let path = if path.is_relative() {
        let trash = item.parent()?.parent()?;
        let top = if trash.parent()?.file_name()? == ".Trash" {
            trash.parent()?.parent()?
        } else {
            trash.parent()?
        };
        top.join(path)
    } else {
        path
    };
    Some((path, date))
}

/// What the Trash holds, each with where it came from.
pub fn trash_list() -> Vec<Entry> {
    let mut entries = Vec::new();
    for trash in trashes() {
        for item in std::fs::read_dir(trash.join("files")).into_iter().flatten().flatten() {
            if let Some(mut entry) = Entry::read(&item.path()) {
                entry.trashed = origin(&entry.path);
                if let Some((from, date)) = &entry.trashed {
                    // Shown by the name it had, dated when it went.
                    entry.name = name(from);
                    entry.hidden = false;
                    entry.modified = deleted_at(date).or(entry.modified);
                }
                entries.push(entry);
            }
        }
    }
    entries
}

/// An info file's DeletionDate (local time, `2026-11-14T10:42:00`).
fn deleted_at(date: &str) -> Option<std::time::SystemTime> {
    use chrono::TimeZone;
    let naive = chrono::NaiveDateTime::parse_from_str(date.trim(), "%Y-%m-%dT%H:%M:%S").ok()?;
    let local = chrono::Local.from_local_datetime(&naive).earliest()?;
    Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(local.timestamp().max(0) as u64))
}

fn restore(item: &Path) -> std::io::Result<PathBuf> {
    let (to, _) = origin(item).ok_or_else(|| std::io::Error::other("no record of where it was"))?;
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let to = free_name(&to, false);
    let stop = AtomicBool::new(false);
    move_one(item, &to, &stop, &mut Progress::default(), &mut |_| {})?;
    if let Some(info) = info_file(item).or_else(|| {
        let files = item.parent()?;
        Some(files.parent()?.join("info").join(format!("{}.trashinfo", name(item))))
    }) {
        let _ = std::fs::remove_file(info);
    }
    Ok(to)
}

/// Whether this path is in a Trash's files/.
pub fn in_trash(path: &Path) -> bool {
    trashes().iter().any(|t| path.starts_with(t.join("files")))
}

pub fn trash_is_empty() -> bool {
    trashes().iter().all(|t| {
        std::fs::read_dir(t.join("files"))
            .map(|mut d| d.next().is_none())
            .unwrap_or(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cabin-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn read_only_folders_inside_still_go() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("locked");
        let gone = dir.join("driver");
        let locked = gone.join("x64/rcraid");
        std::fs::create_dir_all(&locked).unwrap();
        std::fs::write(locked.join("rcraid.sys"), "x").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        assert!(std::fs::remove_dir_all(&gone).is_err(), "as rm -rf finds it");
        remove(&gone).unwrap();
        assert!(!gone.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn taken_names_get_a_number() {
        let dir = scratch("names");
        std::fs::write(dir.join("Report.pdf"), "x").unwrap();
        std::fs::write(dir.join("a.tar.gz"), "x").unwrap();
        std::fs::create_dir(dir.join("v1.2")).unwrap();
        assert_eq!(free_name(&dir.join("new.txt"), false), dir.join("new.txt"));
        assert_eq!(free_name(&dir.join("Report.pdf"), false), dir.join("Report (2).pdf"));
        assert_eq!(free_name(&dir.join("Report.pdf"), true), dir.join("Report (copy).pdf"));
        assert_eq!(free_name(&dir.join("a.tar.gz"), false), dir.join("a (2).tar.gz"));
        assert_eq!(free_name(&dir.join("v1.2"), false), dir.join("v1.2 (2)"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn copies_and_moves_never_overwrite() {
        let dir = scratch("ops");
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(a.join("sub")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("sub/f.txt"), "hello").unwrap();
        std::fs::write(b.join("sub"), "in the way").unwrap();
        let stop = AtomicBool::new(false);
        let out = run(&Op::Copy(vec![a.join("sub")], b.clone()), &stop, &mut |_| {});
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(std::fs::read_to_string(b.join("sub (2)/f.txt")).unwrap(), "hello");
        assert_eq!(std::fs::read_to_string(b.join("sub")).unwrap(), "in the way");
        let out = run(&Op::Move(vec![a.join("sub/f.txt")], b.clone()), &stop, &mut |_| {});
        assert!(b.join("f.txt").is_file() && !a.join("sub/f.txt").exists());
        let back = run(&out.undo.as_ref().unwrap().op(), &stop, &mut |_| {});
        assert!(back.errors.is_empty() && a.join("sub/f.txt").is_file());
        let out = run(&Op::Move(vec![a.clone()], a.join("sub")), &stop, &mut |_| {});
        assert_eq!(out.errors.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn deletion_dates_read() {
        assert!(deleted_at("2026-11-14T10:42:00").is_some());
        assert!(deleted_at("yesterday").is_none());
    }

    #[test]
    fn trashinfo_paths_are_escaped() {
        assert_eq!(trashinfo_path(Path::new("/a b/ü")), "/a%20b/%C3%BC");
    }
}
