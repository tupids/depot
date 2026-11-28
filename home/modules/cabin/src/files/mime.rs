// SPDX-License-Identifier: GPL-3.0-only

//! File types, as the desktop names them (shared-mime-info's database:
//! the same names desktop entries list), their names for people ("PNG
//! image"), the glyph and tint each kind is drawn with, and the apps that
//! open them (mimeapps.list, then the entries that say they can).

use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, RwLock},
};

use cosmic::iced::Color;

use crate::backend::apps::{self, App};

pub const DIRECTORY: &str = "inode/directory";
pub const UNKNOWN: &str = "application/octet-stream";

struct Db {
    /// By extension, lower case ("tar.gz"): weight, type, case sensitive.
    ext: HashMap<String, Vec<(u32, &'static str, bool)>>,
    /// Whole names ("makefile").
    literal: HashMap<String, Vec<(u32, &'static str, bool)>>,
    /// The rest ("*.so.[0-9]*", "README*").
    globs: Vec<(u32, String, &'static str, bool)>,
    parents: HashMap<&'static str, Vec<&'static str>>,
    aliases: HashMap<String, &'static str>,
    /// Where the database is, to read each type's name from.
    roots: Vec<PathBuf>,
}

/// A type's name, kept for the program's life: the database is read once.
fn intern(name: &str) -> &'static str {
    static NAMES: Mutex<Option<std::collections::HashSet<&'static str>>> = Mutex::new(None);
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let names = names.get_or_insert_default();
    if let Some(&known) = names.get(name) {
        return known;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.insert(leaked);
    leaked
}

/// The data dirs, the user's first.
pub fn data_dirs() -> Vec<PathBuf> {
    let home = super::fs::home();
    let mut dirs = vec![
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share")),
    ];
    let system = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned());
    dirs.extend(system.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    dirs.push(PathBuf::from("/run/current-system/sw/share"));
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

fn db() -> &'static Db {
    static DB: OnceLock<Db> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = Db {
            ext: HashMap::new(),
            literal: HashMap::new(),
            globs: Vec::new(),
            parents: HashMap::new(),
            aliases: HashMap::new(),
            roots: Vec::new(),
        };
        // The system's first in XDG_DATA_DIRS wins; a later copy of the same
        // database adds nothing new.
        for dir in data_dirs() {
            let root = dir.join("mime");
            let Ok(globs) = std::fs::read_to_string(root.join("globs2")) else {
                continue;
            };
            db.roots.push(root.clone());
            for line in globs.lines().filter(|l| !l.starts_with('#')) {
                let mut parts = line.split(':');
                let (Some(weight), Some(mime), Some(glob)) = (parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                let cs = parts.any(|flag| flag.split(',').any(|f| f == "cs"));
                let weight = weight.parse().unwrap_or(50);
                let mime = intern(mime);
                let key = |s: &str| if cs { s.to_owned() } else { s.to_lowercase() };
                match glob.strip_prefix("*.") {
                    Some(ext) if !ext.contains(['*', '?', '[']) => {
                        db.ext.entry(key(ext)).or_default().push((weight, mime, cs));
                    }
                    _ if !glob.contains(['*', '?', '[']) => {
                        db.literal.entry(key(glob)).or_default().push((weight, mime, cs));
                    }
                    _ => db.globs.push((weight, key(glob), mime, cs)),
                }
            }
            for line in std::fs::read_to_string(root.join("subclasses"))
                .unwrap_or_default()
                .lines()
            {
                if let Some((child, parent)) = line.split_once(' ') {
                    let parents = db.parents.entry(intern(child)).or_default();
                    let parent = intern(parent);
                    if !parents.contains(&parent) {
                        parents.push(parent);
                    }
                }
            }
            for line in std::fs::read_to_string(root.join("aliases"))
                .unwrap_or_default()
                .lines()
            {
                if let Some((alias, real)) = line.split_once(' ') {
                    db.aliases
                        .entry(alias.to_owned())
                        .or_insert_with(|| intern(real));
                }
            }
        }
        db
    })
}

/// Shell-style matching: `*`, `?` and `[…]` (with `!` and ranges).
fn glob_match(pattern: &[char], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|i| glob_match(rest, &name[i..])),
        Some(('?', rest)) => !name.is_empty() && glob_match(rest, &name[1..]),
        Some(('[', rest)) => {
            let Some(close) = rest.iter().position(|&c| c == ']') else {
                return name.first() == Some(&'[') && glob_match(rest, &name[1..]);
            };
            let Some(&c) = name.first() else {
                return false;
            };
            let (negate, set) = match rest[..close].split_first() {
                Some(('!', set)) => (true, set),
                _ => (false, &rest[..close]),
            };
            let mut hit = false;
            let mut i = 0;
            while i < set.len() {
                if i + 2 < set.len() && set[i + 1] == '-' {
                    hit |= (set[i]..=set[i + 2]).contains(&c);
                    i += 3;
                } else {
                    hit |= set[i] == c;
                    i += 1;
                }
            }
            hit != negate && glob_match(&rest[close + 1..], &name[1..])
        }
        Some((p, rest)) => name.first() == Some(p) && glob_match(rest, &name[1..]),
    }
}

/// A shell pattern against a name (both as given).
pub fn glob(pattern: &str, name: &[char]) -> bool {
    glob_match(&pattern.chars().collect::<Vec<_>>(), name)
}

/// A file's type by its name alone, `UNKNOWN` when the name says nothing.
/// The heaviest match wins, then the longest pattern.
pub fn guess(name: &str) -> &'static str {
    type Found = Option<(u32, usize, &'static str)>;
    fn offer(best: &mut Found, list: Option<&Vec<(u32, &'static str, bool)>>, len: usize, cs: bool) {
        for &(weight, mime, case) in list.into_iter().flatten() {
            if case == cs && best.is_none_or(|(w, l, _)| (weight, len) > (w, l)) {
                *best = Some((weight, len, mime));
            }
        }
    }
    let db = db();
    let lower = name.to_lowercase();
    let mut best: Found = None;
    // Case-blind patterns are kept lower case, the others as written.
    offer(&mut best, db.literal.get(&lower), name.len() + 2, false);
    offer(&mut best, db.literal.get(name), name.len() + 2, true);
    for (i, _) in name.match_indices('.') {
        let ext = &name[i + 1..];
        offer(&mut best, db.ext.get(&ext.to_lowercase()), ext.len() + 2, false);
        offer(&mut best, db.ext.get(ext), ext.len() + 2, true);
    }
    if best.is_none() {
        let lower: Vec<char> = lower.chars().collect();
        let exact: Vec<char> = name.chars().collect();
        for (weight, pattern, mime, cs) in &db.globs {
            let p: Vec<char> = pattern.chars().collect();
            if glob_match(&p, if *cs { &exact } else { &lower })
                && best.is_none_or(|(w, l, _)| (*weight, pattern.len()) > (w, l))
            {
                best = Some((*weight, pattern.len(), mime));
            }
        }
    }
    best.map_or(UNKNOWN, |(_, _, m)| m)
}

/// A file's type, its first bytes asked when the name says nothing.
pub fn detect(path: &Path) -> &'static str {
    if path.is_dir() {
        return DIRECTORY;
    }
    let by_name = guess(&path.file_name().unwrap_or_default().to_string_lossy());
    if by_name != UNKNOWN {
        return by_name;
    }
    let mut head = [0u8; 1024];
    let read = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    let head = &head[..read];
    let magic: &[(&[u8], &str)] = &[
        (b"\x7fELF", "application/x-executable"),
        (b"%PDF-", "application/pdf"),
        (b"\x89PNG", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF8", "image/gif"),
        (b"PK\x03\x04", "application/zip"),
        (b"\x1f\x8b", "application/gzip"),
        (b"#!", "application/x-shellscript"),
    ];
    for (start, mime) in magic {
        if head.starts_with(start) {
            return intern(mime);
        }
    }
    // Text if it reads as UTF-8 (a character cut at the end aside) with no NULs.
    let text = match std::str::from_utf8(head) {
        Ok(_) => true,
        Err(err) => err.error_len().is_none(),
    };
    if text && !head.contains(&0) {
        intern("text/plain")
    } else {
        UNKNOWN
    }
}

/// The type and the ones it's a kind of, nearest first: aliases resolved,
/// every text a text/plain.
pub fn lineage(mime: &str) -> Vec<&'static str> {
    let db = db();
    let start = db.aliases.get(mime).copied().unwrap_or_else(|| intern(mime));
    let mut chain = vec![start];
    let mut i = 0;
    while i < chain.len() {
        for &parent in db.parents.get(chain[i]).map(Vec::as_slice).unwrap_or_default() {
            if !chain.contains(&parent) {
                chain.push(parent);
            }
        }
        i += 1;
    }
    if start.starts_with("text/") && !chain.contains(&"text/plain") {
        chain.push(intern("text/plain"));
    }
    chain
}

/// A type's name for people, from the database ("PNG image"), else the
/// type itself.
pub fn describe(mime: &'static str) -> &'static str {
    static NAMES: RwLock<Option<HashMap<&'static str, &'static str>>> = RwLock::new(None);
    if let Some(name) = NAMES
        .read()
        .ok()
        .and_then(|names| names.as_ref()?.get(mime).copied())
    {
        return name;
    }
    let name = if mime == DIRECTORY {
        "Folder"
    } else {
        db().roots
            .iter()
            .find_map(|root| {
                let xml = std::fs::read_to_string(root.join(format!("{mime}.xml"))).ok()?;
                let start = xml.find("<comment>")? + "<comment>".len();
                let end = start + xml[start..].find("</comment>")?;
                Some(intern(&unxml(&xml[start..end])))
            })
            .unwrap_or(mime)
    };
    if let Ok(mut names) = NAMES.write() {
        names.get_or_insert_default().insert(mime, name);
    }
    name
}

fn unxml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// How a kind of file is drawn: a Tabler glyph and its tint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub icon: &'static str,
    pub tint: Color,
}

/// Whether a file of this type may be a program when it's executable:
/// a binary, a script or any text (GNOME's rule), or an AppImage.
pub fn can_run(mime: &str) -> bool {
    lineage(mime).iter().any(|m| {
        ["application/x-executable", "text/plain", "application/x-iso9660-appimage", "application/vnd.appimage"].contains(m)
    })
}

/// Whether a type is something a handler might run rather than show: a
/// program, a script, a launcher, a package of code.
pub fn runs_code(mime: &str) -> bool {
    lineage(mime).iter().any(|m| {
        [
            "application/x-desktop",
            "application/x-executable",
            "application/x-pie-executable",
            "application/x-sharedlib",
            "application/x-shellscript",
            "application/x-msdownload",
            "application/x-ms-dos-executable",
            "application/vnd.microsoft.portable-executable",
            "application/x-msi",
            "application/x-java-archive",
            "application/vnd.appimage",
            "application/x-appimage",
            "application/x-flatpak",
            "application/x-flatpakref",
            "text/x-python",
            "text/x-python3",
            "application/x-perl",
            "application/x-ruby",
            "text/javascript",
        ]
        .contains(m)
    })
}

pub fn look(mime: &str) -> Look {
    let (icon, tint) = kind(mime);
    Look { icon, tint }
}

/// The yellow of a folder in Windows.
const FOLDER: Color = Color::from_rgb(0.945, 0.753, 0.290);
const PICTURE: Color = Color::from_rgb(0.914, 0.639, 0.706);
const VIDEO: Color = Color::from_rgb(0.949, 0.706, 0.353);
const SOUND: Color = Color::from_rgb(0.561, 0.827, 0.780);
const PDF: Color = Color::from_rgb(0.886, 0.471, 0.541);
const ARCHIVE: Color = Color::from_rgb(0.788, 0.663, 0.478);
const CODE: Color = Color::from_rgb(0.725, 0.651, 0.941);
const DOCUMENT: Color = Color::from_rgb(0.553, 0.722, 0.941);
const SHEET: Color = Color::from_rgb(0.604, 0.820, 0.604);
const SLIDES: Color = Color::from_rgb(0.949, 0.651, 0.353);
const PLAIN: Color = Color::from_rgb(0.80, 0.83, 0.90);
/// A disc's silver-blue, for ISOs and disk images.
const DISC: Color = Color::from_rgb(0.62, 0.78, 0.96);
const APP: Color = Color::from_rgb(0.55, 0.84, 0.86);

fn kind(mime: &str) -> (&'static str, Color) {
    if mime == DIRECTORY {
        return ("folder", FOLDER);
    }
    let lineage = lineage(mime);
    let is = |m: &str| lineage.contains(&m);
    let (top, sub) = mime.split_once('/').unwrap_or((mime, ""));
    match top {
        "image" => return ("photo", PICTURE),
        "video" => return ("movie", VIDEO),
        "audio" => return ("music", SOUND),
        "font" => return ("typography", PLAIN),
        _ => {}
    }
    if is("application/pdf") {
        ("file-type-pdf", PDF)
    } else if sub.contains("spreadsheet") || sub.contains("ms-excel") || sub == "csv" {
        ("file-spreadsheet", SHEET)
    } else if sub.contains("presentation") || sub.contains("powerpoint") {
        ("presentation", SLIDES)
    } else if sub.contains("wordprocessing") || sub.contains("opendocument.text") || sub == "msword" || sub == "rtf" {
        ("file-description", DOCUMENT)
    // Images by their own type, most particular first: their lineage runs
    // AppImage → ISO → disk image, and snap → SquashFS → disk image.
    } else if ["x-iso9660-appimage", "vnd.appimage", "x-appimage"].contains(&sub) {
        ("app-window", APP)
    } else if ["vnd.snap", "vnd.flatpak", "x-flatpak", "vnd.debian.binary-package", "x-rpm", "x-deb"].contains(&sub) {
        ("package", ARCHIVE)
    } else if ["vnd.squashfs", "x-squashfs"].contains(&sub) {
        ("stack-2", ARCHIVE)
    } else if ["vnd.efi.iso", "x-cd-image", "x-iso9660-image"].contains(&sub) {
        ("disc", DISC)
    } else if ["vnd.efi.img", "x-raw-disk-image"].contains(&sub) || sub.contains("disk-image") {
        ("device-floppy", DISC)
    } else if is("application/x-tar") || is("application/x-compressed-tar") || sub.ends_with("-compressed-tar") {
        ("archive", ARCHIVE)
    } else if is("application/zip")
        || is("application/x-tar")
        || is("application/gzip")
        || is("application/x-compressed-tar")
        // Every compressed tar: x-zstd-compressed-tar, x-xz-compressed-tar…
        || sub.ends_with("-compressed-tar")
        || ["x-7z-compressed", "vnd.rar", "x-rar", "x-xz", "zstd", "x-zstd", "x-bzip2", "x-bzip", "x-bzip3", "x-lzma", "x-lz4", "x-brotli", "x-cpio"].contains(&sub)
    {
        ("file-zip", ARCHIVE)
    } else if ["x-executable", "x-sharedlib", "x-pie-executable", "x-msdownload"].contains(&sub) {
        ("app-window", PLAIN)
    } else if top == "text" && sub != "plain"
        || ["json", "xml", "javascript", "x-shellscript", "toml", "yaml", "x-yaml", "sql", "x-perl", "x-ruby", "x-php", "x-python", "wasm"].contains(&sub)
        || sub.ends_with("+json")
        || sub.ends_with("+xml")
    {
        ("file-code", CODE)
    } else if top == "text" || is("text/plain") {
        ("file-text", PLAIN)
    } else {
        ("file", PLAIN)
    }
}

/// What the desktop says opens what: mimeapps.list's defaults, added and
/// removed apps, and every app that opens files.
struct Openers {
    apps: Vec<App>,
    defaults: HashMap<String, Vec<String>>,
    added: HashMap<String, Vec<String>>,
    removed: HashMap<String, Vec<String>>,
}

static OPENERS: RwLock<Option<std::sync::Arc<Openers>>> = RwLock::new(None);

/// The lists in the spec's order: config dirs then data dirs, each with
/// the desktop's own list (`cosmic-mimeapps.list`) before the plain one.
fn mimeapps_files() -> Vec<PathBuf> {
    let home = super::fs::home();
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let config_dirs = std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".to_owned());
    let desktops: Vec<String> = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .filter(|d| !d.is_empty())
        .map(str::to_lowercase)
        .collect();
    let dirs = std::iter::once(config)
        .chain(config_dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from))
        .chain(data_dirs().into_iter().map(|d| d.join("applications")));
    let mut files = Vec::new();
    for dir in dirs {
        files.extend(desktops.iter().map(|d| dir.join(format!("{d}-mimeapps.list"))));
        files.push(dir.join("mimeapps.list"));
    }
    files
}

fn id(desktop: &str) -> String {
    desktop.trim().trim_end_matches(".desktop").to_lowercase()
}

/// Reads the apps and the lists again (in the background: it reads every
/// desktop entry). Until it's done the last reading stands.
pub fn reload() {
    let mut openers = Openers {
        apps: apps::openers(),
        defaults: HashMap::new(),
        added: HashMap::new(),
        removed: HashMap::new(),
    };
    for file in mimeapps_files() {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let mut group = String::new();
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                group = name.to_owned();
                continue;
            }
            let Some((mime, ids)) = line.split_once('=') else {
                continue;
            };
            let target = match group.as_str() {
                "Default Applications" => &mut openers.defaults,
                "Added Associations" => &mut openers.added,
                "Removed Associations" => &mut openers.removed,
                _ => continue,
            };
            let list = target.entry(mime.trim().to_owned()).or_default();
            for app in ids.split(';').filter(|i| !i.trim().is_empty()).map(id) {
                if !list.contains(&app) {
                    list.push(app);
                }
            }
        }
    }
    if let Ok(mut slot) = OPENERS.write() {
        *slot = Some(std::sync::Arc::new(openers));
    }
}

/// The apps that open this type, the default first; none if the apps
/// aren't read yet.
pub fn apps_for(mime: &str) -> Vec<App> {
    let Some(openers) = OPENERS.read().ok().and_then(|o| o.clone()) else {
        return Vec::new();
    };
    let lineage = lineage(mime);
    let mut found: Vec<App> = Vec::new();
    let push = |app: &App, found: &mut Vec<App>| {
        if !found.iter().any(|f| f.id == app.id) {
            found.push(app.clone());
        }
    };
    let by_id = |id: &str| openers.apps.iter().find(|a| a.id == id);
    for m in &lineage {
        for id in openers.defaults.get(*m).into_iter().flatten() {
            if let Some(app) = by_id(id) {
                push(app, &mut found);
            }
        }
    }
    for m in &lineage {
        let removed = openers.removed.get(*m);
        for id in openers.added.get(*m).into_iter().flatten() {
            if let Some(app) = by_id(id) {
                push(app, &mut found);
            }
        }
        let mut listing: Vec<&App> = openers
            .apps
            .iter()
            .filter(|a| a.mime.iter().any(|am| am == m || db().aliases.get(am).is_some_and(|r| r == m)))
            .filter(|a| !removed.is_some_and(|r| r.contains(&a.id)))
            .collect();
        // Specialists first: a picture viewer before a browser that also
        // shows pictures (the share of its types of this kind).
        let top = m.split('/').next().unwrap_or_default();
        let share = |a: &App| {
            let same = a.mime.iter().filter(|t| t.split('/').next() == Some(top)).count();
            same * 100 / a.mime.len().max(1)
        };
        listing.sort_by_key(|a| (std::cmp::Reverse(share(a)), a.name.to_lowercase()));
        for app in listing {
            push(app, &mut found);
        }
    }
    found
}

/// The app a double click starts for this type.
pub fn default_app(mime: &str) -> Option<App> {
    apps_for(mime).into_iter().next()
}

/// A type's name inside a sentence: "plain text document", "PDF document".
pub fn spoken(mime: &'static str) -> String {
    let name = describe(mime);
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(first), Some(second)) if first.is_uppercase() && second.is_lowercase() => {
            first.to_lowercase().chain(name[first.len_utf8()..].chars()).collect()
        }
        _ => name.to_owned(),
    }
}

/// Whether the explorer itself opens this type (an archive it goes into, a
/// disk image it mounts): it's the default, or nothing else is.
pub fn ours(mime: &str) -> bool {
    default_app(mime).is_none_or(|app| app.file == format!("{}.desktop", super::APP_ID))
}

/// A command line kept as an app of its own, so it can be a type's default
/// for every app (xdg-open runs desktop entries): a hidden entry in the
/// user's applications folder, one per command, listing the types it's
/// been made the default for. Its file name, for a mimeapps list.
pub fn save_command(command: &str, terminal: bool, mime: &str) -> std::io::Result<String> {
    use sha2::Digest;
    let command = crate::backend::apps::with_files(command.trim());
    if command.contains('\n') {
        return Err(std::io::Error::other("a command is one line"));
    }
    let hash = sha2::Sha256::digest(format!("{command}\n{terminal}"));
    let file = format!("cabin-command-{:02x}{:02x}{:02x}{:02x}.desktop", hash[0], hash[1], hash[2], hash[3]);
    let dir = dirs::data_dir().unwrap_or_else(|| super::fs::home().join(".local/share")).join("applications");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(&file);
    // The types it opens already, and this one.
    let mut types: Vec<String> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| text.lines().find_map(|l| l.strip_prefix("MimeType=").map(str::to_owned)))
        .map(|list| list.split(';').filter(|t| !t.is_empty()).map(str::to_owned).collect())
        .unwrap_or_default();
    if !types.iter().any(|t| t == mime) {
        types.push(mime.to_owned());
    }
    // Named for its program ("nvim"), as the Open With list shows it.
    let program = command.split_whitespace().next().unwrap_or("Command").trim_matches(['"', '\'']);
    let name = std::path::Path::new(program).file_name().map_or(program.into(), |n| n.to_string_lossy());
    // shortcut: the command goes in as typed, not re-escaped for a desktop entry's string rules (a `\` in it reads as an escape); fine for ordinary commands.
    let text = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nComment=Made in Files' Open With: {command}\nExec={command}\nTerminal={terminal}\nNoDisplay=true\nMimeType={};\n",
        types.join(";")
    );
    let aside = path.with_extension("desktop.new");
    std::fs::write(&aside, text)?;
    std::fs::rename(&aside, &path)?;
    Ok(file)
}

/// An app (its desktop file's name) made a type's default: written to the
/// desktop's own list in the config folder (`cosmic-mimeapps.list`), which
/// outranks the plain `mimeapps.list` (home-manager's, a link not to be
/// written), for xdg-open, GTK's apps and the portal as for the explorer.
pub fn set_default(mime: &str, desktop_file: &str) -> std::io::Result<()> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| super::fs::home().join(".config"));
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .and_then(|d| d.split(':').find(|d| !d.is_empty()).map(str::to_lowercase))
        .unwrap_or_else(|| "cosmic".to_owned());
    let file = config.join(format!("{desktop}-mimeapps.list"));
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    // Written whole beside it, then put in its place.
    let aside = file.with_extension("list.new");
    std::fs::write(&aside, with_default(&text, mime, desktop_file))?;
    std::fs::rename(&aside, &file)?;
    reload();
    Ok(())
}

/// A mimeapps list with `mime`'s default set to `desktop` (in its
/// Default Applications group, made if missing), all else as it was.
fn with_default(text: &str, mime: &str, desktop: &str) -> String {
    let line = format!("{mime}={desktop}\n");
    let mut out = String::new();
    let (mut in_defaults, mut done) = (false, false);
    for row in text.lines() {
        if row.trim_start().starts_with('[') {
            if in_defaults && !done {
                out.push_str(&line);
                done = true;
            }
            in_defaults = row.trim() == "[Default Applications]";
        } else if in_defaults && row.split_once('=').is_some_and(|(key, _)| key.trim() == mime) {
            if !done {
                out.push_str(&line);
                done = true;
            }
            continue;
        }
        out.push_str(row);
        out.push('\n');
    }
    if !done {
        if !in_defaults {
            out.push_str("[Default Applications]\n");
        }
        out.push_str(&line);
    }
    out
}

/// Every app that opens files, by name: Open With's "Other app".
pub fn all_openers() -> Vec<App> {
    let Some(openers) = OPENERS.read().ok().and_then(|o| o.clone()) else {
        return Vec::new();
    };
    let mut apps = openers.apps.clone();
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_default_is_set_in_its_group_and_nothing_else_moves() {
        let before = "[Added Associations]\ntext/plain=a.desktop\n\n[Default Applications]\ntext/plain=old.desktop\nimage/png=view.desktop\n";
        let after = with_default(before, "text/plain", "New.desktop");
        assert_eq!(
            after,
            "[Added Associations]\ntext/plain=a.desktop\n\n[Default Applications]\ntext/plain=New.desktop\nimage/png=view.desktop\n"
        );
        // No such group yet: made; an empty list likewise.
        assert_eq!(with_default("[Added Associations]\nx/y=a.desktop\n", "x/y", "b.desktop"),
            "[Added Associations]\nx/y=a.desktop\n[Default Applications]\nx/y=b.desktop\n");
        assert_eq!(with_default("", "x/y", "b.desktop"), "[Default Applications]\nx/y=b.desktop\n");
        // A new type in the group: added at its end, before the next group.
        assert_eq!(with_default("[Default Applications]\na/b=c.desktop\n[Other]\nk=v\n", "x/y", "d.desktop"),
            "[Default Applications]\na/b=c.desktop\nx/y=d.desktop\n[Other]\nk=v\n");
    }

    #[test]
    fn globs_match_like_a_shell() {
        let m = |p: &str, n: &str| {
            glob_match(&p.chars().collect::<Vec<_>>(), &n.chars().collect::<Vec<_>>())
        };
        assert!(m("*.so.[0-9]*", "libfoo.so.1.2"));
        assert!(!m("*.so.[0-9]*", "libfoo.so.x"));
        assert!(m("readme*", "readme.md"));
        assert!(m("[!a]bc", "xbc"));
        assert!(!m("[!a]bc", "abc"));
        assert!(m("a?c", "abc"));
    }

    /// Needs the system's shared-mime-info.
    #[test]
    #[ignore = "reads this machine's mime database"]
    fn names_say_what_files_are() {
        assert_eq!(guess("photo.PNG"), "image/png");
        assert_eq!(guess("archive.tar.gz"), "application/x-compressed-tar");
        assert_eq!(guess("main.rs"), "text/rust");
        assert_eq!(guess("Makefile"), "text/x-makefile");
        assert_eq!(guess("noext"), UNKNOWN);
        assert_eq!(describe("image/png"), "PNG image");
        assert!(lineage("text/rust").contains(&"text/plain"));
        assert_eq!(look("application/x-compressed-tar").icon, "archive");
        assert_eq!(look("application/x-zstd-compressed-tar").icon, "archive");
        // By what the database calls them now, not their older aliases.
        assert_eq!(look(guess("debian.iso")).icon, "disc");
        assert_eq!(look(guess("sd.img")).icon, "device-floppy");
        assert_eq!(look(guess("Krita.AppImage")).icon, "app-window");
        assert_eq!(look(guess("hello.snap")).icon, "package");
        assert_eq!(look(guess("root.squashfs")).icon, "stack-2");
        // What may be run when it's executable: programs, scripts, text, AppImages.
        assert!(can_run("application/x-executable") && can_run("application/x-shellscript"));
        assert!(can_run(guess("notes.txt")) && can_run(guess("Krita.AppImage")));
        assert!(!can_run(guess("photo.png")) && !can_run(guess("report.pdf")) && !can_run(guess("a.zip")));
        assert_eq!(look("application/zip").icon, "file-zip");
        assert!(runs_code("application/x-desktop"));
        assert!(runs_code("application/x-shellscript"));
        assert!(!runs_code("text/plain"));
        assert!(!runs_code("image/png"));
        reload();
        let apps: Vec<String> = apps_for("text/plain").into_iter().map(|a| a.name).collect();
        println!("text/plain opens with {apps:?}");
        let apps: Vec<String> = apps_for("image/png").into_iter().map(|a| a.name).collect();
        println!("image/png opens with {apps:?}");
    }
}
