// SPDX-License-Identifier: GPL-3.0-only

//! What's in a folder, read off the disk: names, sizes, dates and kinds,
//! sorted as a person expects (folders first, numbers in order); the places
//! the sidebar lists; and the search under a folder, by fd.

use std::{
    cmp::Ordering,
    io::{BufRead, BufReader},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};

use super::mime;

/// One file or folder as listed.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    /// A folder, or a link to one.
    pub dir: bool,
    pub link: bool,
    pub hidden: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Its type by name ("image/png"; "inode/directory" for a folder).
    pub mime: &'static str,
    /// The filesystem it's on: a drop on another one copies.
    pub dev: u64,
    /// In the Trash: where it was, and when it went (as the info file
    /// writes it, `2026-11-14T10:42:00`).
    pub trashed: Option<(PathBuf, String)>,
}

impl Entry {
    /// What a path is now, a link's target's kind for a link (a broken one
    /// as itself).
    pub fn read(path: &Path) -> Option<Entry> {
        let own = std::fs::symlink_metadata(path).ok()?;
        let link = own.file_type().is_symlink();
        let meta = if link {
            std::fs::metadata(path).unwrap_or(own)
        } else {
            own
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let dir = meta.is_dir();
        Some(Entry {
            hidden: name.starts_with('.'),
            mime: if dir {
                mime::DIRECTORY
            } else {
                mime::guess(&name)
            },
            name,
            path: path.to_owned(),
            dir,
            link,
            size: if dir { 0 } else { meta.len() },
            modified: meta.modified().ok(),
            dev: meta.dev(),
            trashed: None,
        })
    }
}

/// Everything in a folder, unsorted.
pub fn list(dir: &Path) -> std::io::Result<Vec<Entry>> {
    Ok(std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| Entry::read(&e.path()))
        .collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Sort {
    #[default]
    Name,
    Size,
    Modified,
    Kind,
}

/// The order things are listed in: folders first, then by the column,
/// names in natural order to break ties.
pub fn compare(a: &Entry, b: &Entry, sort: Sort, descending: bool) -> Ordering {
    if a.dir != b.dir {
        return b.dir.cmp(&a.dir);
    }
    let by = match sort {
        Sort::Name => Ordering::Equal,
        Sort::Size => a.size.cmp(&b.size),
        Sort::Modified => a.modified.cmp(&b.modified),
        Sort::Kind => mime::describe(a.mime).cmp(mime::describe(b.mime)),
    };
    let by = by.then_with(|| natural(&a.name, &b.name));
    if descending { by.reverse() } else { by }
}

/// Names as a person orders them: case aside, runs of digits by value
/// ("file 2" before "file 10"), a leading dot aside.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.trim_start_matches('.'), b.trim_start_matches('.'));
    let mut x = a.chars().peekable();
    let mut y = b.chars().peekable();
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        digits.push(c);
                        it.next();
                    }
                    digits
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let (m, n) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let by = m.len().cmp(&n.len()).then_with(|| m.cmp(n));
                if by != Ordering::Equal {
                    return by;
                }
            }
            (Some(c), Some(d)) => {
                let by = c.to_lowercase().cmp(d.to_lowercase());
                if by != Ordering::Equal {
                    return by;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// A size as the Files of other desktops write it: "1.2 MB" (powers of
/// 1000), "512 bytes".
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["kB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return if bytes == 1 {
            "1 byte".to_owned()
        } else {
            format!("{bytes} bytes")
        };
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.95 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if value < 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

/// When, as near as matters: "10:42" today, "Yesterday 18:03", "Tue 09:15"
/// this week, "12 Nov" this year, "12 Nov 2024" before.
pub fn when(time: SystemTime) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Ok(since) = time.duration_since(SystemTime::UNIX_EPOCH) else {
        return String::new();
    };
    let Some(then) = Local.timestamp_opt(since.as_secs() as i64, 0).single() else {
        return String::new();
    };
    let now = Local::now();
    let days = (now.date_naive() - then.date_naive()).num_days();
    match days {
        0 => then.format("%H:%M").to_string(),
        1 => then.format("Yesterday %H:%M").to_string(),
        2..=6 => then.format("%a %H:%M").to_string(),
        _ if then.year() == now.year() => then.format("%-d %b").to_string(),
        _ => then.format("%-d %b %Y").to_string(),
    }
}

/// A path as a file:// URI, everything but the safe bytes escaped.
pub fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// A file:// URI's path (a bare path passes as itself); other schemes none.
pub fn uri_path(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    if uri.starts_with('/') {
        return Some(PathBuf::from(uri));
    }
    let rest = uri.strip_prefix("file://")?;
    // file://host/path: only this machine's.
    let rest = &rest[rest.find('/')?..];
    Some(PathBuf::from(std::ffi::OsString::from_vec(unescape(rest))))
}

/// `%XX` undone.
pub fn unescape(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(value) =
                u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16)
        {
            out.push(value);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// A place in the sidebar.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
    /// A Tabler icon.
    pub icon: &'static str,
}

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// Home and the user's folders (Desktop, Documents…), those that exist.
pub fn places() -> Vec<Place> {
    let home = home();
    let mut places = vec![Place {
        name: "Home".into(),
        path: home.clone(),
        icon: "home",
    }];
    for (dir, icon) in [
        (dirs::desktop_dir(), "device-desktop"),
        (dirs::document_dir(), "file-text"),
        (dirs::download_dir(), "download"),
        (dirs::audio_dir(), "music"),
        (dirs::picture_dir(), "photo"),
        (dirs::video_dir(), "movie"),
    ] {
        if let Some(dir) = dir.filter(|d| d != &home && d.is_dir()) {
            places.push(Place {
                name: dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: dir,
                icon,
            });
        }
    }
    places
}

/// The bookmarks GTK's file chooser and Files keep (`gtk-3.0/bookmarks`):
/// `file:///path Optional name` a line; folders that are gone left out.
pub fn bookmarks() -> Vec<Place> {
    let Some(file) = dirs::config_dir().map(|c| c.join("gtk-3.0/bookmarks")) else {
        return Vec::new();
    };
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (uri, name) = line.split_once(' ').unwrap_or((line, ""));
            let path = uri_path(uri)?;
            let name = if name.is_empty() {
                path.file_name()?.to_string_lossy().into_owned()
            } else {
                name.to_owned()
            };
            path.is_dir().then_some(Place {
                name,
                path,
                icon: "bookmark",
            })
        })
        .collect()
}

/// Adds or drops a bookmark.
pub fn set_bookmark(path: &Path, on: bool) -> std::io::Result<()> {
    let Some(file) = dirs::config_dir().map(|c| c.join("gtk-3.0/bookmarks")) else {
        return Ok(());
    };
    let uri = file_uri(path);
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|l| l.split(' ').next() != Some(uri.as_str()))
        .collect();
    if on {
        lines.push(&uri);
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&file, lines.join("\n") + "\n")
}

/// The disks: the whole computer, then whatever is mounted for the user
/// (USB sticks under /run/media, /media, /mnt), with their free room.
pub fn drives() -> Vec<(Place, Option<(u64, u64)>)> {
    let mut drives = vec![(
        Place {
            name: "Computer".into(),
            path: PathBuf::from("/"),
            icon: "device-desktop",
        },
        room(Path::new("/")),
    )];
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    for line in mounts.lines() {
        let Some(point) = line.split(' ').nth(4) else {
            continue;
        };
        let point = PathBuf::from(String::from_utf8_lossy(&unescape_octal(point)).into_owned());
        let user = point.starts_with("/run/media") || point.starts_with("/media");
        let mnt = point.starts_with("/mnt") && point != Path::new("/mnt");
        if !(user || mnt) || drives.iter().any(|(p, _)| p.path == point) {
            continue;
        }
        drives.push((
            Place {
                name: point
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                icon: if user { "usb" } else { "server" },
                path: point.clone(),
            },
            room(&point),
        ));
    }
    drives
}

/// mountinfo writes a space as `\040`.
fn unescape_octal(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && let Ok(value) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 4]).unwrap_or(""), 8)
        {
            out.push(value);
            i += 4;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// Whether the filesystem holding this path is mounted read-only (a disc,
/// an image mounted so, a drive with its lock on).
pub fn read_only(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string and a zeroed struct for the kernel to fill.
    unsafe { libc::statvfs(c.as_ptr(), &mut stat) == 0 && stat.f_flag & libc::ST_RDONLY != 0 }
}

/// Whether things can be made, changed or removed in a folder: its
/// filesystem isn't read-only, and it's the user's to write to.
pub fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: a valid C string.
    !read_only(dir) && unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

/// Free and total bytes on the filesystem holding this path.
pub fn room(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string and a zeroed struct for the kernel to fill.
    if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let block = stat.f_frsize as u64;
    Some((stat.f_bavail as u64 * block, stat.f_blocks as u64 * block))
}

/// The search under a folder: fd, names holding the words in any case,
/// at most `MAX_FOUND`, hidden ones only when shown. Each batch of finds
/// goes to `found` as it comes; returns when fd is done or `stop` is set.
pub const MAX_FOUND: usize = 2000;

pub fn search(
    root: &Path,
    query: &str,
    hidden: bool,
    stop: &std::sync::atomic::AtomicBool,
    mut found: impl FnMut(Vec<Entry>) -> bool,
) {
    use std::sync::atomic::Ordering::Relaxed;
    let mut command = std::process::Command::new("fd");
    command
        .args([
            "--ignore-case",
            "--fixed-strings",
            "--no-ignore",
            "--absolute-path",
            "--color=never",
            "--print0",
        ])
        .arg(format!("--max-results={MAX_FOUND}"))
        .args(hidden.then_some("--hidden"))
        .arg("--")
        .arg(query)
        .arg(root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            tracing::warn!("files: no fd to search with: {err}");
            return;
        }
    };
    let Some(stdout) = child.stdout.take() else {
        return;
    };
    let mut reader = BufReader::new(stdout);
    let mut batch = Vec::new();
    let mut sent = std::time::Instant::now();
    let mut line = Vec::new();
    loop {
        if stop.load(Relaxed) {
            let _ = child.kill();
            break;
        }
        line.clear();
        match reader.read_until(0, &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.last() == Some(&0) {
            line.pop();
        }
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(std::ffi::OsStr::from_bytes(&line));
        // fd ends a folder with a slash.
        let path = PathBuf::from(path.to_string_lossy().trim_end_matches('/'));
        if path == root {
            continue;
        }
        if let Some(entry) = Entry::read(&path) {
            batch.push(entry);
        }
        if sent.elapsed().as_millis() > 80 && !batch.is_empty() {
            if !found(std::mem::take(&mut batch)) {
                let _ = child.kill();
                break;
            }
            sent = std::time::Instant::now();
        }
    }
    if !batch.is_empty() {
        found(batch);
    }
    let _ = child.wait();
}

/// What the explorer remembers between runs.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub grid: bool,
    pub hidden: bool,
    pub sort: Sort,
    pub descending: bool,
    /// The sidebar's width, and the list's Size, Modified and Type
    /// columns', as dragged.
    pub sidebar: f32,
    pub size_w: f32,
    pub date_w: f32,
    pub kind_w: f32,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            grid: false,
            hidden: false,
            sort: Sort::Name,
            descending: false,
            sidebar: super::SIDEBAR_W,
            size_w: 96.0,
            date_w: 150.0,
            kind_w: 170.0,
        }
    }
}

fn prefs_file() -> PathBuf {
    dirs::state_dir()
        .unwrap_or_else(|| home().join(".local/state"))
        .join("cabin/files.json")
}

impl Prefs {
    pub fn load() -> Self {
        std::fs::read(prefs_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let file = prefs_file();
        if let Some(parent) = file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(file, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_sort_naturally() {
        let mut names = vec!["file10", "File2", "file1", ".hidden", "a", "B", "file02b"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["a", "B", "file1", "File2", "file02b", "file10", ".hidden"]);
    }

    #[test]
    fn sizes_read_as_elsewhere() {
        assert_eq!(size(0), "0 bytes");
        assert_eq!(size(1), "1 byte");
        assert_eq!(size(999), "999 bytes");
        assert_eq!(size(1_234), "1.2 kB");
        assert_eq!(size(45_600_000), "46 MB");
        assert_eq!(size(999_960), "1.0 MB");
    }

    #[test]
    fn uris_go_both_ways() {
        let path = Path::new("/home/t/My Files/ü#1.txt");
        let uri = file_uri(path);
        assert_eq!(uri, "file:///home/t/My%20Files/%C3%BC%231.txt");
        assert_eq!(uri_path(&uri).as_deref(), Some(path));
        assert_eq!(uri_path("file://localhost/tmp").as_deref(), Some(Path::new("/tmp")));
        assert_eq!(uri_path("https://x/y"), None);
        assert_eq!(unescape_octal(r"/run/media/t/My\040Disk"), b"/run/media/t/My Disk");
    }
}
