// SPDX-License-Identifier: GPL-3.0-only

//! Archives: made from a selection (zip, 7z, or a tar plain or compressed
//! with gzip, zstd, xz, bzip2, lz4 or brotli; or one file compressed on its
//! own) and browsed like folders without unpacking them: zip, 7z and every
//! tar, wheels and jars (zips), and a single compressed file
//! (`notes.txt.gz`, holding `notes.txt`).
//!
//! Reading: a zip's directory is read off its end, a 7z's header likewise;
//! a tar is walked header by header (a plain one seeking over the data, a
//! compressed one decompressing on the fly, nothing written), and the
//! listing kept while the file stays the same. A single compressed file's
//! size is what its format records, if it does. Opening or extracting a
//! few members unpacks only those, reading a tar or 7z no further than the
//! last of them.
//!
//! What a hostile archive can't do here:
//! - climb out of where it unpacks: `.`, `..` and a leading `/` are
//!   dropped, links aren't unpacked, setuid bits are dropped, and it
//!   unpacks into a new file or folder;
//! - fill the disk: an extraction stops a margin short of the free space,
//!   and a zip or 7z member giving more than it declared is refused;
//! - take the memory: decoders refuse dictionaries over `MEM_LIMIT_KB`
//!   (xz, 7z, its header too; zstd keeps its own 128 MiB; brotli's large
//!   window is refused), a tar's long-name and pax records over
//!   `MAX_META`, and more than `MAX_MEMBERS` members;
//! - keep a core busy: a listing decompresses at most `LIST_BUDGET`, and
//!   gives up when the folder it's for is left.

use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    fs::{File, Metadata},
    io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    },
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, SystemTime},
};

use chrono::{Datelike, Local, TimeZone, Timelike};

use super::{
    fs::{self, Entry},
    mime,
    ops::{self, Progress},
};

/// The most a decoder may take for its dictionary or window, in KiB.
const MEM_LIMIT_KB: u32 = 512 * 1024;
/// The most a tar's long-name or pax record may be.
const MAX_META: u64 = 64 * 1024;
/// The most members an archive may hold and still be browsed.
const MAX_MEMBERS: usize = 1_000_000;
/// The most a listing decompresses (a compressed tar is read through to list).
const LIST_BUDGET: u64 = 256 << 30;
/// Room an extraction leaves free on the disk it writes to.
const RESERVE: u64 = 1 << 30;

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

fn too_many() -> io::Error {
    invalid(format!("more than {MAX_MEMBERS} items: too many to browse"))
}

/// How an archive is made beyond its format.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// The format's own level (see `Format::levels`); its default if none.
    pub level: Option<u32>,
    /// zip and 7z only (`Format::encrypts`): AES-256, a 7z's names too.
    pub password: Option<Secret>,
}

/// A password, kept out of logs.
#[derive(Clone, PartialEq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// What to do when something unpacked would land on a name already there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// Unpacked beside it, under a free name.
    KeepBoth,
    /// What's there goes to the Trash first.
    Replace,
    /// Left out.
    Skip,
}

/// How a stream is compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Squeeze {
    None,
    Gz,
    Zst,
    Xz,
    Bz2,
    Lz4,
    Br,
}

impl Squeeze {
    fn suffix(self) -> &'static str {
        match self {
            Squeeze::None => "",
            Squeeze::Gz => ".gz",
            Squeeze::Zst => ".zst",
            Squeeze::Xz => ".xz",
            Squeeze::Bz2 => ".bz2",
            Squeeze::Lz4 => ".lz4",
            Squeeze::Br => ".br",
        }
    }

    /// A file's stream, decompressed as it's read.
    fn open(self, archive: &Path) -> io::Result<Box<dyn Read>> {
        self.decode(File::open(archive)?)
    }

    /// What comes from `from` (an archive file, perhaps counted as it's
    /// read), decompressed: xz on several threads when that's safe
    /// (`xz_parallel`), else streamed on one.
    fn decode<R: Read + Seek + 'static>(self, mut from: R) -> io::Result<Box<dyn Read>> {
        if self == Squeeze::Xz {
            // The check reads the index at the end: back to the start either way.
            let parallel = xz_parallel(&mut from);
            from.seek(SeekFrom::Start(0))?;
            if parallel {
                let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(XZ_THREADS);
                return Ok(Box::new(lzma_rust2::XzReaderMt::new(BufReader::new(from), false, threads as u32)?));
            }
        }
        let mut file = BufReader::new(from);
        Ok(match self {
            Squeeze::None => Box::new(file),
            Squeeze::Gz => Box::new(flate2::read::MultiGzDecoder::new(file)),
            // zstd refuses windows over 128 MiB by itself.
            Squeeze::Zst => Box::new(zstd::stream::read::Decoder::with_buffer(file)?),
            Squeeze::Xz => Box::new(lzma_rust2::XzReader::new_mem_limit(file, true, MEM_LIMIT_KB)),
            Squeeze::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(file)),
            Squeeze::Lz4 => Box::new(lz4_flex::frame::FrameDecoder::new(file)),
            Squeeze::Br => {
                if file.fill_buf()?.first().is_some_and(|&b| large_window(b)) {
                    return Err(invalid("a brotli stream asking for a window over 16 MiB"));
                }
                Box::new(brotli::Decompressor::new(file, 1 << 16))
            }
        })
    }

    /// What `fill` writes, compressed into `out` and finished. `size`, when
    /// known, goes in the header of the formats that keep one (zstd, lz4).
    fn write(
        self,
        out: BufWriter<File>,
        size: Option<u64>,
        level: Option<u32>,
        fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
        let level = level.or(self.levels().map(|(_, _, default)| default)).unwrap_or(0);
        match self {
            Squeeze::None => {
                let mut out = out;
                fill(&mut out)?;
                out.flush()
            }
            Squeeze::Gz => {
                let mut z = flate2::write::GzEncoder::new(out, flate2::Compression::new(level));
                fill(&mut z)?;
                z.finish()?.flush()
            }
            Squeeze::Zst => {
                let mut z = zstd::stream::write::Encoder::new(out, level as i32)?;
                z.multithread(threads)?;
                z.set_pledged_src_size(size)?;
                fill(&mut z)?;
                z.finish()?.flush()
            }
            Squeeze::Xz => {
                let mut options = lzma_rust2::XzOptions::with_preset(level);
                // Threads take a block each: xz's own size for them, 3× the 8 MiB dictionary.
                options.set_block_size(std::num::NonZeroU64::new(24 << 20));
                let mut z = lzma_rust2::XzWriterMt::new(out, options, threads)?;
                fill(&mut z)?;
                z.finish()?.flush()
            }
            Squeeze::Bz2 => {
                let mut z = bzip2::write::BzEncoder::new(out, bzip2::Compression::new(level));
                fill(&mut z)?;
                z.finish()?.flush()
            }
            Squeeze::Lz4 => {
                let info = lz4_flex::frame::FrameInfo::new().content_size(size);
                let mut z = lz4_flex::frame::FrameEncoder::with_frame_info(info, out);
                fill(&mut z)?;
                z.finish().map_err(io::Error::other)?.flush()
            }
            Squeeze::Br => {
                let mut z = brotli::CompressorWriter::new(out, 1 << 16, level, 22);
                fill(&mut z)?;
                // A flush shows a write error; letting go finishes the stream.
                z.flush()?;
                z.into_inner().flush()
            }
        }
    }
}

impl Squeeze {
    /// Its levels: (fastest, smallest, default); none for lz4 (one speed
    /// here) and for no compression.
    fn levels(self) -> Option<(u32, u32, u32)> {
        match self {
            Squeeze::Gz => Some((1, 9, 6)),
            Squeeze::Zst => Some((1, 19, 3)),
            Squeeze::Xz => Some((0, 9, 6)),
            Squeeze::Bz2 => Some((1, 9, 9)),
            Squeeze::Br => Some((0, 11, 9)),
            Squeeze::None | Squeeze::Lz4 => None,
        }
    }
}

/// Whether a brotli stream's first byte asks for a "large window" (up to
/// 1 GiB, which the decoder would allocate; it takes them by default).
fn large_window(first: u8) -> bool {
    first & 1 == 1 && (first >> 1) & 7 == 0 && (first >> 4) & 7 == 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZ,
    Tar(Squeeze),
    /// One file compressed on its own (`notes.txt.gz`).
    Single(Squeeze),
}

/// Names that mark an archive; the longest that fits wins.
const NAMES: [(&str, Format); 22] = [
    (".zip", Format::Zip),
    (".whl", Format::Zip),
    (".jar", Format::Zip),
    (".7z", Format::SevenZ),
    (".tar", Format::Tar(Squeeze::None)),
    (".tar.gz", Format::Tar(Squeeze::Gz)),
    (".tgz", Format::Tar(Squeeze::Gz)),
    (".tar.zst", Format::Tar(Squeeze::Zst)),
    (".tzst", Format::Tar(Squeeze::Zst)),
    (".tar.xz", Format::Tar(Squeeze::Xz)),
    (".txz", Format::Tar(Squeeze::Xz)),
    (".tar.bz2", Format::Tar(Squeeze::Bz2)),
    (".tbz2", Format::Tar(Squeeze::Bz2)),
    (".tbz", Format::Tar(Squeeze::Bz2)),
    (".tar.lz4", Format::Tar(Squeeze::Lz4)),
    (".tar.br", Format::Tar(Squeeze::Br)),
    (".gz", Format::Single(Squeeze::Gz)),
    (".zst", Format::Single(Squeeze::Zst)),
    (".xz", Format::Single(Squeeze::Xz)),
    (".bz2", Format::Single(Squeeze::Bz2)),
    (".lz4", Format::Single(Squeeze::Lz4)),
    (".br", Format::Single(Squeeze::Br)),
];

impl Format {
    /// What Compress offers for any selection, in its order.
    pub const MADE: [Format; 9] = [
        Format::Zip,
        Format::SevenZ,
        Format::Tar(Squeeze::Gz),
        Format::Tar(Squeeze::Zst),
        Format::Tar(Squeeze::Xz),
        Format::Tar(Squeeze::Bz2),
        Format::Tar(Squeeze::Lz4),
        Format::Tar(Squeeze::Br),
        Format::Tar(Squeeze::None),
    ];

    /// What it also offers for one file: compressed alone, no tar.
    pub const SINGLE: [Format; 6] = [
        Format::Single(Squeeze::Gz),
        Format::Single(Squeeze::Zst),
        Format::Single(Squeeze::Xz),
        Format::Single(Squeeze::Bz2),
        Format::Single(Squeeze::Lz4),
        Format::Single(Squeeze::Br),
    ];

    pub fn extension(self) -> String {
        match self {
            Format::Zip => "zip".into(),
            Format::SevenZ => "7z".into(),
            Format::Tar(squeeze) => format!("tar{}", squeeze.suffix()),
            Format::Single(squeeze) => squeeze.suffix().trim_start_matches('.').into(),
        }
    }

    /// The kind of archive a file is, by its name.
    pub fn of(path: &Path) -> Option<Format> {
        let name = path.file_name()?.to_str()?.to_lowercase();
        NAMES
            .iter()
            .filter(|(ext, _)| name.len() > ext.len() && name.ends_with(ext))
            .max_by_key(|(ext, _)| ext.len())
            .map(|(_, format)| *format)
    }

    /// Whether listing it means decompressing all of it (a compressed tar).
    pub fn read_through(self) -> bool {
        matches!(self, Format::Tar(squeeze) if squeeze != Squeeze::None)
    }

    /// Its levels: (fastest, smallest, default), if it has a choice.
    pub fn levels(self) -> Option<(u32, u32, u32)> {
        match self {
            // Deflate's own 1–9; 7z's LZMA2 presets.
            Format::Zip | Format::SevenZ => Some((1, 9, 6)),
            Format::Tar(squeeze) | Format::Single(squeeze) => squeeze.levels(),
        }
    }

    /// Whether it can take a password.
    pub fn encrypts(self) -> bool {
        matches!(self, Format::Zip | Format::SevenZ)
    }

    /// What the Compress dialog offers: zip, 7z and every tar, or for one
    /// file not wrapped in a tar, zip, 7z and each compressor alone.
    pub fn choices(wrapped: bool) -> Vec<Format> {
        if wrapped {
            Format::MADE.to_vec()
        } else {
            [Format::Zip, Format::SevenZ].into_iter().chain(Format::SINGLE).collect()
        }
    }

    /// The name an archive of these is offered: the one folder's; the one
    /// file's without its extension, or whole when compressed alone (it
    /// comes back as it was); "Archive" for several.
    pub fn offered_name(self, names: &[&str], one_file: bool) -> String {
        match names {
            [one] if one_file && !matches!(self, Format::Single(_)) => match one.rfind('.') {
                Some(i) if i > 0 => one[..i].to_owned(),
                _ => (*one).to_owned(),
            },
            [one] => (*one).to_owned(),
            _ => "Archive".to_owned(),
        }
    }
}

/// One thing in an archive, by its path inside.
#[derive(Clone, Debug)]
struct Member {
    path: PathBuf,
    dir: bool,
    /// Unpacked; 0 when not known (a single file whose format keeps none).
    size: u64,
    modified: Option<SystemTime>,
}

/// A member's path, with nothing that climbs out of where it unpacks.
fn clean(path: &Path) -> PathBuf {
    path.components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .collect()
}

/// A single compressed file's one member: its name without the suffix.
fn single_name(archive: &Path) -> PathBuf {
    let name = ops::name(archive);
    let cut = name.rfind('.').filter(|&i| i > 0).unwrap_or(name.len());
    PathBuf::from(&name[..cut])
}

/// What's in a folder inside an archive (`inner`, empty for the top), as
/// the explorer lists a folder: each at `archive/inner/name`, a path that
/// `member` turns back. Folders a tar names only by the files in them
/// are listed too, each as big as all it holds. From the listings kept
/// (`open_db`) while the archive is as it was; else listed from it, and
/// kept. Gives up once `stop` is set.
pub fn list(archive: &Path, inner: &Path, stop: &AtomicBool, read: &Arc<AtomicU64>) -> io::Result<Vec<Entry>> {
    let stamp = stamp_of(archive)?;
    let db = open_db().map_err(|err| tracing::warn!("archive listings can't be kept: {err}")).ok();
    if let Some(db) = &db
        && let Some(id) = known(db, archive, stamp)
        && let Ok(found) = children(db, id, archive, inner)
    {
        return Ok(found);
    }
    let (_, folders) = listed(archive, stamp, db, stop, read)?;
    Ok(folders
        .get(inner)
        .map(|rows| rows.iter().map(|(name, row)| entry(archive, inner, name, row)).collect())
        .unwrap_or_default())
}

/// How many files an archive holds, and how big they are unpacked. Kept
/// with its listing; else it's listed (a compressed tar read through,
/// `Format::read_through`), and kept.
pub fn summary(archive: &Path, stop: &AtomicBool) -> io::Result<(u64, u64)> {
    let stamp = stamp_of(archive)?;
    let db = open_db().ok();
    if let Some(db) = &db
        && let Some(id) = known(db, archive, stamp)
        && let Ok(totals) = db.query_row("SELECT files, bytes FROM archives WHERE id = ?1", [id], |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64))
        })
    {
        return Ok(totals);
    }
    let (members, _) = listed(archive, stamp, db, stop, &Arc::default())?;
    Ok(totals(&members))
}

fn totals(members: &[Member]) -> (u64, u64) {
    let files = members.iter().filter(|m| !m.dir);
    (files.clone().count() as u64, files.map(|m| m.size).sum())
}

/// A listed entry's path inside its archive.
pub fn member(archive: &Path, entry: &Path) -> PathBuf {
    entry.strip_prefix(archive).map(Path::to_owned).unwrap_or_default()
}

/// A path as an archive's listing names one (`photos.zip/2024/a.jpg`, as a
/// drag out of it carries): the archive, and the member's path inside.
pub fn split(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let archive = path.ancestors().skip(1).find(|a| Format::of(a).is_some() && a.is_file())?;
    Some((archive.to_owned(), member(archive, path)))
}

/// Where files opened from archives are unpacked.
fn cache_root() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("cabin-files/archives")
}

/// Where files opened from one archive are unpacked: a folder of its own.
pub fn cache_for(archive: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    archive.hash(&mut hash);
    cache_root().join(format!("{:016x}", hash.finish()))
}

/// The files an earlier run opened from archives, gone; and listings not
/// looked at for a month.
pub fn sweep_cache() {
    let _ = std::fs::remove_dir_all(cache_root());
    if listings_db().exists()
        && let Ok(db) = open_db()
    {
        let month_ago = secs(SystemTime::now()).0 - 30 * 24 * 3600;
        let _ = db.execute("DELETE FROM archives WHERE used < ?1", [month_ago]);
    }
}

/// When an archive was as listed: its time, size and inode (a file
/// swapped in under the same name is listed again).
type Stamp = (SystemTime, u64, u64);

fn stamp_of(archive: &Path) -> io::Result<Stamp> {
    let meta = std::fs::metadata(archive)?;
    Ok((meta.modified()?, meta.len(), meta.ino()))
}

/// Every member, read from the archive itself; the archive's bytes read
/// so far counted in `read` (a compressed tar is read through: how far is
/// how far along).
fn members(archive: &Path, stop: &AtomicBool, read: &Arc<AtomicU64>) -> io::Result<Vec<Member>> {
    let format = Format::of(archive).ok_or_else(|| io::Error::other("not an archive"))?;
    let stamp = stamp_of(archive)?;
    let list = match format {
        Format::Zip => zip_members(archive)?,
        Format::SevenZ => sevenz_members(archive)?,
        // Plain: the data between headers is seeked over, not read.
        Format::Tar(Squeeze::None) => {
            let mut file = BufReader::new(File::open(archive)?);
            tar_walk(&mut file, stop, |r, n| {
                r.seek_relative(i64::try_from(n).map_err(|_| invalid("a tar member too large"))?)
            })?
        }
        Format::Tar(squeeze) => {
            let counted = Tallied {
                inner: File::open(archive)?,
                read: read.clone(),
            };
            let mut read = Budget {
                inner: squeeze.decode(counted)?,
                left: LIST_BUDGET,
                stop,
            };
            tar_walk(&mut read, stop, |r, n| {
                if io::copy(&mut r.take(n), &mut io::sink())? < n {
                    return Err(invalid("a tar cut short"));
                }
                Ok(())
            })?
        }
        Format::Single(squeeze) => vec![Member {
            path: single_name(archive),
            dir: false,
            size: claimed(archive, squeeze).unwrap_or(0),
            modified: Some(stamp.0),
        }],
    };
    Ok(list)
}

// ---- listings kept

/// Something in a folder of an archive, as kept.
struct Row {
    dir: bool,
    /// A folder's: all it holds, unpacked.
    size: u64,
    modified: Option<SystemTime>,
}

/// Archive listings, kept in one SQLite database in the cache (the
/// user's alone: they show what's inside). Each folder's entries lie
/// together under an index, so a folder is read from its own rows, not
/// the whole listing, and nothing stays in memory between looks. The
/// tests' go elsewhere, out of the real cache.
fn listings_db() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join(format!("cabin-archive-listings-{}.sqlite", std::process::id()));
    }
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("cabin-files/listings.sqlite")
}

fn open_db() -> rusqlite::Result<rusqlite::Connection> {
    let path = listings_db();
    if let Some(dir) = path.parent() {
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
    }
    let db = rusqlite::Connection::open(&path)?;
    // The cache folder may be anyone's to read: the listings aren't (SQLite
    // gives its -wal and -shm files the same mode).
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    db.busy_timeout(Duration::from_secs(10))?;
    // Kept in the file once set; another connection switching it at the
    // same moment may refuse this one without waiting, which is fine.
    let _ = db.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()));
    db.execute_batch(
        "PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS archives (
             id INTEGER PRIMARY KEY,
             path BLOB NOT NULL UNIQUE,
             secs INTEGER NOT NULL, nanos INTEGER NOT NULL, len INTEGER NOT NULL, ino INTEGER NOT NULL,
             files INTEGER NOT NULL, bytes INTEGER NOT NULL,
             used INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS entries (
             archive INTEGER NOT NULL REFERENCES archives(id) ON DELETE CASCADE,
             folder BLOB NOT NULL,
             name BLOB NOT NULL,
             dir INTEGER NOT NULL,
             size INTEGER NOT NULL,
             modified INTEGER,
             PRIMARY KEY (archive, folder, name)
         ) WITHOUT ROWID;",
    )?;
    Ok(db)
}

fn secs(time: SystemTime) -> (i64, i64) {
    let since = time.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    (since.as_secs() as i64, i64::from(since.subsec_nanos()))
}

/// The archive's id among those kept, if it's as it was when listed; its
/// use noted (`sweep_cache` drops those unused for a month).
fn known(db: &rusqlite::Connection, archive: &Path, stamp: Stamp) -> Option<i64> {
    let (s, n) = secs(stamp.0);
    let id: i64 = db
        .query_row(
            "SELECT id FROM archives WHERE path = ?1 AND secs = ?2 AND nanos = ?3 AND len = ?4 AND ino = ?5",
            rusqlite::params![archive.as_os_str().as_bytes(), s, n, stamp.1 as i64, stamp.2 as i64],
            |r| r.get(0),
        )
        .ok()?;
    let _ = db.execute("UPDATE archives SET used = ?1 WHERE id = ?2", [secs(SystemTime::now()).0, id]);
    Some(id)
}

/// Every member as kept (folders a tar names only by what's in them too,
/// sized as all they hold), if the archive is as it was when listed.
fn kept_members(db: &rusqlite::Connection, archive: &Path, stamp: Stamp) -> Option<Vec<Member>> {
    let id = known(db, archive, stamp)?;
    let mut query = db.prepare("SELECT folder, name, dir, size, modified FROM entries WHERE archive = ?1").ok()?;
    let rows = query
        .query_map([id], |r| {
            let folder = PathBuf::from(OsString::from_vec(r.get::<_, Vec<u8>>(0)?));
            Ok(Member {
                path: folder.join(OsString::from_vec(r.get::<_, Vec<u8>>(1)?)),
                dir: r.get(2)?,
                size: r.get::<_, i64>(3)? as u64,
                modified: r.get::<_, Option<i64>>(4)?.map(|s| SystemTime::UNIX_EPOCH + Duration::from_secs(s.max(0) as u64)),
            })
        })
        .ok()?;
    rows.collect::<rusqlite::Result<Vec<_>>>().ok()
}

/// One folder's entries, from its rows alone.
fn children(db: &rusqlite::Connection, id: i64, archive: &Path, inner: &Path) -> rusqlite::Result<Vec<Entry>> {
    let mut query = db.prepare_cached("SELECT name, dir, size, modified FROM entries WHERE archive = ?1 AND folder = ?2")?;
    let rows = query.query_map(rusqlite::params![id, inner.as_os_str().as_bytes()], |r| {
        let name = OsString::from_vec(r.get::<_, Vec<u8>>(0)?);
        let row = Row {
            dir: r.get(1)?,
            size: r.get::<_, i64>(2)? as u64,
            modified: r
                .get::<_, Option<i64>>(3)?
                .map(|s| SystemTime::UNIX_EPOCH + Duration::from_secs(s.max(0) as u64)),
        };
        Ok(entry(archive, inner, &name, &row))
    })?;
    rows.collect()
}

/// An entry as the explorer lists it: at `archive/inner/name`.
fn entry(archive: &Path, inner: &Path, name: &OsStr, row: &Row) -> Entry {
    let shown = name.to_string_lossy().into_owned();
    Entry {
        hidden: shown.starts_with('.'),
        mime: if row.dir { mime::DIRECTORY } else { mime::guess(&shown) },
        path: archive.join(inner).join(name),
        name: shown,
        dir: row.dir,
        link: false,
        size: row.size,
        modified: row.modified,
        dev: 0,
        trashed: None,
    }
}

/// Every folder's contents (the top's under the empty path): folders named
/// only by what's in them too, a folder as big as all it holds. Keyed by
/// names' own bytes (shown as text, found again as they are).
fn by_folder(members: &[Member]) -> HashMap<PathBuf, HashMap<OsString, Row>> {
    let mut folders: HashMap<PathBuf, HashMap<OsString, Row>> = HashMap::new();
    for m in members {
        let parts: Vec<&OsStr> = m.path.iter().collect();
        let mut folder = PathBuf::new();
        for (i, part) in parts.iter().enumerate() {
            let own = i + 1 == parts.len();
            let row = folders
                .entry(folder.clone())
                .or_default()
                .entry(part.to_os_string())
                .or_insert(Row { dir: true, size: 0, modified: None });
            if own {
                row.dir = m.dir;
                row.modified = m.modified;
            }
            if !m.dir {
                if own {
                    row.size = m.size;
                } else {
                    row.size += m.size;
                }
            }
            folder.push(part);
        }
    }
    folders
}

/// Listed from the archive itself, and kept (if the database is there).
#[allow(clippy::type_complexity)]
fn listed(
    archive: &Path,
    stamp: Stamp,
    db: Option<rusqlite::Connection>,
    stop: &AtomicBool,
    read: &Arc<AtomicU64>,
) -> io::Result<(Vec<Member>, HashMap<PathBuf, HashMap<OsString, Row>>)> {
    let members = members(archive, stop, read)?;
    let folders = by_folder(&members);
    if let Some(mut db) = db
        && let Err(err) = keep(&mut db, archive, stamp, &members, &folders)
    {
        tracing::warn!("{}'s listing not kept: {err}", archive.display());
    }
    Ok((members, folders))
}

/// A listing kept, in place of any older one of the same archive.
fn keep(
    db: &mut rusqlite::Connection,
    archive: &Path,
    stamp: Stamp,
    members: &[Member],
    folders: &HashMap<PathBuf, HashMap<OsString, Row>>,
) -> rusqlite::Result<()> {
    let (files, bytes) = totals(members);
    let (s, n) = secs(stamp.0);
    let path = archive.as_os_str().as_bytes();
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM archives WHERE path = ?1", [path])?;
    tx.execute(
        "INSERT INTO archives (path, secs, nanos, len, ino, files, bytes, used) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![path, s, n, stamp.1 as i64, stamp.2 as i64, files as i64, bytes as i64, secs(SystemTime::now()).0],
    )?;
    let id = tx.last_insert_rowid();
    {
        let mut add = tx.prepare("INSERT OR REPLACE INTO entries (archive, folder, name, dir, size, modified) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        for (folder, rows) in folders {
            for (name, row) in rows {
                add.execute(rusqlite::params![
                    id,
                    folder.as_os_str().as_bytes(),
                    name.as_bytes(),
                    row.dir,
                    row.size as i64,
                    row.modified.map(|t| secs(t).0),
                ])?;
            }
        }
    }
    tx.commit()
}

/// A file read through, its bytes counted as they go.
struct Tallied {
    inner: File,
    read: Arc<AtomicU64>,
}

impl Read for Tallied {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.fetch_add(n as u64, Relaxed);
        Ok(n)
    }
}

impl Seek for Tallied {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

/// Decoded bytes against a budget, until stopped: a listing that would
/// read past `LIST_BUDGET`, or whose folder was left, gives up.
struct Budget<'a, R> {
    inner: R,
    left: u64,
    stop: &'a AtomicBool,
}

impl<R: Read> Read for Budget<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.stop.load(Relaxed) {
            return Err(stopped());
        }
        if self.left == 0 {
            return Err(invalid(format!("more than {} unpacked: too big to browse", fs::size(LIST_BUDGET))));
        }
        let cap = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buf[..cap])?;
        self.left -= n as u64;
        Ok(n)
    }
}

/// A tar's members, header by header; `skip` passes over data (a seek in a
/// plain tar, a read in a compressed one). Done here rather than by the tar
/// crate, which reads a long-name or pax record whole whatever its size: one
/// over `MAX_META` is refused before it's read. A pax `size` stands for the
/// header's (a member over 8 GiB is passed over whole), and a GNU sparse
/// file's real size is listed.
fn tar_walk<R: Read>(
    r: &mut R,
    stop: &AtomicBool,
    mut skip: impl FnMut(&mut R, u64) -> io::Result<()>,
) -> io::Result<Vec<Member>> {
    let mut out = Vec::new();
    let mut block = [0u8; 512];
    // What the records before a member say about it.
    let mut long_name: Option<Vec<u8>> = None;
    let mut pax: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    loop {
        if stop.load(Relaxed) {
            return Err(stopped());
        }
        if !read_block(r, &mut block)? || block.iter().all(|&b| b == 0) {
            break;
        }
        if !checksum_ok(&block) {
            return Err(invalid("not a tar header where one should be"));
        }
        let kind = block[156];
        let size = number(&block[124..136])?;
        if matches!(kind, b'L' | b'K' | b'x' | b'g') {
            if size > MAX_META {
                return Err(invalid("a tar name or pax record too large to trust"));
            }
            let mut data = vec![0; size as usize];
            r.read_exact(&mut data)?;
            skip(r, padded(size)? - size)?;
            match kind {
                b'L' => long_name = Some(until_nul(&data).to_vec()),
                b'x' => pax = pax_records(&data),
                // A long link target, or records for the whole archive: nothing listed uses them.
                _ => {}
            }
            continue;
        }
        let mut path = long_name.take().unwrap_or_else(|| header_name(&block));
        let mut data = size;
        let mut real = size;
        let since_epoch = |s: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
        let mut modified = number(&block[136..148]).ok().map(since_epoch);
        // An old GNU sparse file: its real size in the header, its map maybe in more headers.
        if kind == b'S' {
            real = number(&block[483..495])?;
            let mut more = block[482] != 0;
            while more {
                if !read_block(r, &mut block)? {
                    return Err(invalid("a tar cut short"));
                }
                more = block[504] != 0;
            }
        }
        for (key, value) in pax.drain(..) {
            match key.as_slice() {
                b"path" | b"GNU.sparse.name" => path = value,
                b"size" => {
                    data = decimal(&value)?;
                    real = data;
                }
                b"GNU.sparse.realsize" | b"GNU.sparse.size" => real = decimal(&value)?,
                b"mtime" => {
                    let whole = value.split(|&c| c == b'.').next().unwrap_or_default();
                    modified = decimal(whole).ok().map(since_epoch);
                }
                _ => {}
            }
        }
        let dir = kind == b'5' || kind == b'D' || (path.ends_with(b"/") && matches!(kind, b'0' | 0));
        let shown = dir || matches!(kind, b'0' | 0 | b'7' | b'1' | b'2' | b'S');
        let path = clean(Path::new(OsStr::from_bytes(&path)));
        if shown && !path.as_os_str().is_empty() {
            out.push(Member {
                path,
                dir,
                size: if dir { 0 } else { real },
                modified,
            });
            if out.len() > MAX_MEMBERS {
                return Err(too_many());
            }
        }
        skip(r, padded(data)?)?;
    }
    Ok(out)
}

/// One 512-byte block; false at the end of the stream.
fn read_block<R: Read>(r: &mut R, block: &mut [u8; 512]) -> io::Result<bool> {
    let mut got = 0;
    while got < block.len() {
        match r.read(&mut block[got..]) {
            Ok(0) if got == 0 => return Ok(false),
            Ok(0) => return Err(invalid("a tar cut short")),
            Ok(n) => got += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(true)
}

/// A header's sum, counted with its own field as spaces, either way old
/// tars did (bytes unsigned, or signed).
fn checksum_ok(block: &[u8; 512]) -> bool {
    let Ok(stored) = number(&block[148..156]) else {
        return false;
    };
    let field = |i: usize| (148..156).contains(&i);
    let unsigned: u64 = block.iter().enumerate().map(|(i, &b)| if field(i) { 32 } else { b as u64 }).sum();
    let signed: i64 = block.iter().enumerate().map(|(i, &b)| if field(i) { 32 } else { b as i8 as i64 }).sum();
    stored == unsigned || stored as i64 == signed
}

/// A header's number: octal digits, or (GNU, for sizes over 8 GiB)
/// big-endian binary when the first byte's top bit is set.
fn number(field: &[u8]) -> io::Result<u64> {
    let bad = || invalid("a tar header with a bad number");
    match field.first() {
        Some(0xff) => Err(bad()),
        Some(&first) if first & 0x80 != 0 => field[1..].iter().try_fold(u64::from(first & 0x7f), |n, &b| {
            n.checked_mul(256).and_then(|n| n.checked_add(b.into())).ok_or_else(bad)
        }),
        _ => {
            let start = field.iter().position(|&c| c != b' ' && c != 0).unwrap_or(field.len());
            let rest = &field[start..];
            let digits = &rest[..rest.iter().position(|&c| c == b' ' || c == 0).unwrap_or(rest.len())];
            digits.iter().try_fold(0u64, |n, &c| {
                if !(b'0'..=b'7').contains(&c) {
                    return Err(bad());
                }
                n.checked_mul(8).and_then(|n| n.checked_add((c - b'0').into())).ok_or_else(bad)
            })
        }
    }
}

/// A pax number, written in decimal.
fn decimal(value: &[u8]) -> io::Result<u64> {
    std::str::from_utf8(value)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .ok_or_else(|| invalid("a pax record with a bad number"))
}

/// A data size rounded up to whole blocks.
fn padded(n: u64) -> io::Result<u64> {
    n.checked_add(511).map(|n| n & !511).ok_or_else(|| invalid("a tar member too large"))
}

fn until_nul(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len())]
}

/// A member's name in its header: POSIX ustar's prefix and name (GNU's
/// "ustar  " keeps other things where the prefix would be), or the name.
fn header_name(block: &[u8; 512]) -> Vec<u8> {
    let name = until_nul(&block[..100]);
    if &block[257..263] == b"ustar\0" {
        let prefix = until_nul(&block[345..500]);
        if !prefix.is_empty() {
            return [prefix, b"/", name].concat();
        }
    }
    name.to_vec()
}

/// A pax record list's keys and values (`<length> <key>=<value>\n` each);
/// reading stops at anything malformed.
fn pax_records(mut data: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut out = Vec::new();
    while let Some(space) = data.iter().position(|&c| c == b' ') {
        let Some(len) = std::str::from_utf8(&data[..space]).ok().and_then(|s| s.parse::<usize>().ok()) else {
            break;
        };
        if len <= space + 1 || len > data.len() {
            break;
        }
        let record = &data[space + 1..len];
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Some(eq) = record.iter().position(|&c| c == b'=') {
            out.push((record[..eq].to_vec(), record[eq + 1..].to_vec()));
        }
        data = &data[len..];
    }
    out
}

fn zip_open(archive: &Path) -> io::Result<zip::ZipArchive<BufReader<File>>> {
    zip::ZipArchive::new(BufReader::new(File::open(archive)?)).map_err(io::Error::other)
}

fn zip_members(archive: &Path) -> io::Result<Vec<Member>> {
    let mut zip = zip_open(archive)?;
    if zip.len() > MAX_MEMBERS {
        return Err(too_many());
    }
    let mut out = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        // Raw: the directory's facts, nothing decompressed.
        let file = zip.by_index_raw(i).map_err(io::Error::other)?;
        let Some(path) = file.enclosed_name().map(|p| clean(&p)) else {
            continue;
        };
        out.push(Member {
            path,
            dir: file.is_dir(),
            size: file.size(),
            modified: file.last_modified().and_then(from_zip_time),
        });
    }
    Ok(out)
}

/// A 7z, its header decoded within the memory limit too.
fn sevenz_open(archive: &Path) -> io::Result<sevenz_rust2::ArchiveReader<File>> {
    let password = sevenz_rust2::Password::empty();
    sevenz_rust2::ArchiveReader::new_with_memory_limit(File::open(archive)?, password, MEM_LIMIT_KB as usize)
        .map_err(io::Error::other)
}

fn sevenz_members(archive: &Path) -> io::Result<Vec<Member>> {
    let reader = sevenz_open(archive)?;
    let files = &reader.archive().files;
    if files.len() > MAX_MEMBERS {
        return Err(too_many());
    }
    Ok(files
        .iter()
        .filter(|f| !f.is_anti_item())
        .map(|f| Member {
            path: clean(Path::new(f.name())),
            dir: f.is_directory(),
            size: f.size(),
            modified: f.has_last_modified_date.then(|| SystemTime::from(f.last_modified_date())),
        })
        .filter(|m| !m.path.as_os_str().is_empty())
        .collect())
}

/// What a single compressed file says it holds, where its format records
/// it: gzip's trailer (the last member's, cut at 4 GiB), the first zstd or
/// lz4 frame's header, xz's index. A claim, not a count: extraction checks
/// what really comes out.
fn claimed(archive: &Path, squeeze: Squeeze) -> Option<u64> {
    let mut file = File::open(archive).ok()?;
    match squeeze {
        Squeeze::Gz => {
            let tail = read_at(&mut file, SeekFrom::End(-4), 4)?;
            Some(u32::from_le_bytes(tail.try_into().ok()?).into())
        }
        Squeeze::Zst => zstd::zstd_safe::get_frame_content_size(&head(&mut file, 18)?).ok().flatten(),
        Squeeze::Lz4 => {
            let h = head(&mut file, 14)?;
            // Its magic, then flags whose bit 3 puts an 8-byte size after the block descriptor.
            let sized = h.len() == 14 && h[..4] == [0x04, 0x22, 0x4d, 0x18] && h[4] & 0x08 != 0;
            sized.then(|| u64::from_le_bytes(h[6..14].try_into().unwrap_or_default()))
        }
        Squeeze::Xz => xz_size(&mut file),
        Squeeze::None | Squeeze::Bz2 | Squeeze::Br => None,
    }
}

fn read_at(file: &mut (impl Read + Seek), from: SeekFrom, n: usize) -> Option<Vec<u8>> {
    file.seek(from).ok()?;
    let mut bytes = vec![0; n];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// Up to `n` bytes from the start.
fn head(file: &mut File, n: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(n).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The unpacked size an xz file's index records (its last stream's; none
/// if padding follows it, or the index is over 16 MiB).
fn xz_size(file: &mut File) -> Option<u64> {
    let (_, blocks) = xz_index(file)?;
    blocks.iter().try_fold(0u64, |total, (_, unpacked)| total.checked_add(*unpacked))
}

/// An xz file's index (that of its last stream): its own size, and each
/// block's unpadded and unpacked sizes. None if padding follows it, or
/// the index is over 16 MiB.
fn xz_index(file: &mut (impl Read + Seek)) -> Option<(u64, Vec<(u64, u64)>)> {
    let foot = read_at(file, SeekFrom::End(-12), 12)?;
    if &foot[10..12] != b"YZ" {
        return None;
    }
    let index_size = (u64::from(u32::from_le_bytes(foot[4..8].try_into().ok()?)) + 1) * 4;
    if index_size > 16 << 20 {
        return None;
    }
    let index = read_at(file, SeekFrom::End(-12 - index_size as i64), index_size as usize)?;
    // An indicator byte, the number of blocks, then each block's
    // (unpadded size, unpacked size), all as varints.
    if index.first() != Some(&0) {
        return None;
    }
    let mut at = 1;
    let count = varint(&index, &mut at)?;
    let mut blocks = Vec::new();
    for _ in 0..count.min(1 << 20) {
        let unpadded = varint(&index, &mut at)?;
        blocks.push((unpadded, varint(&index, &mut at)?));
    }
    (blocks.len() as u64 == count).then_some((index_size, blocks))
}

/// The most threads an xz file is decoded on, and the largest block one
/// may take: the parallel decoder holds each block whole (in, out, and its
/// dictionary), at the size the file's own index claims.
const XZ_THREADS: usize = 8;
const XZ_BLOCK_MAX: u64 = 32 << 20;

/// Whether an xz file can be decoded on several threads without the risk
/// a crafted index brings: one stream (every block in the index checked),
/// several blocks, none unpacking past `XZ_BLOCK_MAX` (`xz`'s own are
/// 24 MiB). Else it's streamed on one thread, within its memory limit.
fn xz_parallel(file: &mut (impl Read + Seek)) -> bool {
    let Some((index_size, blocks)) = xz_index(file) else {
        return false;
    };
    let Ok(len) = file.seek(SeekFrom::End(0)) else {
        return false;
    };
    // Blocks lie padded to 4 bytes between the stream's 12-byte header
    // and its index and 12-byte footer: all of the file, so one stream.
    let stored = blocks.iter().try_fold(0u64, |sum, (unpadded, _)| sum.checked_add(unpadded.div_ceil(4) * 4));
    blocks.len() > 1
        && blocks.iter().all(|&(unpadded, unpacked)| unpacked <= XZ_BLOCK_MAX && unpadded <= XZ_BLOCK_MAX + (1 << 16))
        && stored.and_then(|s| s.checked_add(24 + index_size)) == Some(len)
}

fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut n = 0u64;
    for shift in (0..63).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        n |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

/// A zip's time, which is local time with no zone.
fn from_zip_time(t: zip::DateTime) -> Option<SystemTime> {
    let day = chrono::NaiveDate::from_ymd_opt(t.year().into(), t.month().into(), t.day().into())?;
    let at = day.and_hms_opt(t.hour().into(), t.minute().into(), t.second().into())?;
    Local.from_local_datetime(&at).earliest().map(SystemTime::from)
}

fn to_zip_time(t: SystemTime) -> Option<zip::DateTime> {
    let at = chrono::DateTime::<Local>::from(t);
    zip::DateTime::from_date_and_time(
        u16::try_from(at.year()).ok()?,
        at.month() as u8,
        at.day() as u8,
        at.hour() as u8,
        at.minute() as u8,
        at.second() as u8,
    )
    .ok()
}

/// What a stop breaks off with. Not `Interrupted`: `io::copy` would read
/// again on that.
fn stopped() -> io::Error {
    io::Error::other("stopped")
}

/// A reader that tells how far it's got, and fails once stopped.
struct Counted<'a, R> {
    inner: R,
    stop: &'a AtomicBool,
    done: &'a mut Progress,
    progress: &'a mut dyn FnMut(Progress),
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.stop.load(Relaxed) {
            return Err(stopped());
        }
        let n = self.inner.read(buf)?;
        self.done.bytes += n as u64;
        (self.progress)(self.done.clone());
        Ok(n)
    }
}

/// How much one extraction may still write, and how far it's got.
struct Room<'a> {
    left: u64,
    stop: &'a AtomicBool,
    done: Progress,
    progress: &'a mut dyn FnMut(Progress),
}

impl Room<'_> {
    /// A member's bytes into a new file at `dest` (its folders made), with
    /// its permissions less setuid and the like. No more than it `declared`
    /// (a zip's or 7z's own size; a tar's reader keeps to its own) nor than
    /// is left: past either, the file goes and the extraction stops.
    fn unpack(&mut self, from: impl Read, dest: &Path, mode: Option<u32>, declared: Option<u64>) -> io::Result<()> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let limit = declared.map_or(self.left, |d| d.min(self.left));
        let mut out = File::create(dest)?;
        let mut from = Counted {
            inner: from.take(limit.saturating_add(1)),
            stop: self.stop,
            done: &mut self.done,
            progress: &mut *self.progress,
        };
        let wrote = io::copy(&mut from, &mut out)?;
        if wrote > limit {
            drop(out);
            let _ = std::fs::remove_file(dest);
            return Err(io::Error::other(match declared {
                Some(d) if d < self.left => "a member larger than it says it is",
                _ => "it would fill the disk",
            }));
        }
        self.left -= wrote;
        if let Some(mode) = mode {
            let _ = out.set_permissions(std::fs::Permissions::from_mode(mode & 0o777));
        }
        Ok(())
    }
}

/// Members (by path inside; a folder with all under it) unpacked into
/// `to`, each under its own name there (a free one if taken), telling
/// `progress` as bytes go. What it made, at the top.
pub fn extract(
    archive: &Path,
    wanted: &[PathBuf],
    to: &Path,
    taken: Taken,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> io::Result<Vec<PathBuf>> {
    let format = Format::of(archive).ok_or_else(|| io::Error::other("not an archive"))?;
    // Each wanted member's place, a name already there handled as `taken`
    // says. Only these can clash: what's under them goes somewhere new.
    let mut places: Vec<(PathBuf, PathBuf)> = Vec::new();
    for want in wanted.iter().map(|w| clean(w)).filter(|w| !w.as_os_str().is_empty()) {
        let at = to.join(want.file_name().unwrap_or_default());
        let root = match (std::fs::symlink_metadata(&at).is_ok(), taken) {
            (false, _) => at,
            (true, Taken::KeepBoth) => ops::free_name(&at, false),
            (true, Taken::Skip) => continue,
            (true, Taken::Replace) => {
                ops::trash(&at)?;
                at
            }
        };
        places.push((want, root));
    }
    let (wanted, roots): (Vec<PathBuf>, Vec<PathBuf>) = places.into_iter().unzip();
    // Where a member goes, if it's wanted.
    let target = |path: &Path| {
        wanted.iter().zip(&roots).find_map(|(w, root)| {
            // Joining "" would end it in a slash, as a folder.
            let rest = path.strip_prefix(w).ok()?;
            Some(if rest.as_os_str().is_empty() { root.clone() } else { root.join(rest) })
        })
    };
    // Listed first, which also vets a tar's headers before the tar crate
    // reads them: the listing kept while the archive is as it was then
    // (vetted when it was made), else made now, and kept.
    let stamp = stamp_of(archive)?;
    let listed = match open_db().ok().and_then(|db| kept_members(&db, archive, stamp)) {
        Some(listed) => listed,
        None => listed(archive, stamp, open_db().ok(), stop, &Arc::default())?.0,
    };
    let total: u64 = listed
        .iter()
        .filter(|m| !m.dir && target(&m.path).is_some())
        .map(|m| m.size)
        .sum();
    // What may be written: the disk's free space less a margin. The sizes
    // above are the archive's word; `Room` holds it to what comes out.
    let free = to.ancestors().find_map(fs::room).map_or(u64::MAX, |(free, _)| free);
    let left = free.saturating_sub(RESERVE);
    if total > left {
        return Err(io::Error::other(format!("it needs {}, and {} is free", fs::size(total), fs::size(free))));
    }
    let mut room = Room {
        left,
        stop,
        done: Progress { bytes: 0, total },
        progress,
    };
    // Only files wanted: a stream is read no further than the last of them.
    let files = wanted.iter().all(|w| listed.iter().any(|m| !m.dir && m.path == *w));
    let mut left = if files { wanted.len() } else { usize::MAX };
    let mut made: Vec<PathBuf> = Vec::new();
    // Told each member unpacked: its root noted, whether all are out.
    let mut unpacked = |path: &Path, dest: &Path, made: &mut Vec<PathBuf>| {
        if let Some(root) = roots.iter().find(|r| dest.starts_with(r))
            && !made.contains(root)
        {
            made.push(root.clone());
        }
        if wanted.iter().any(|w| w == path) {
            left = left.saturating_sub(1);
        }
        left == 0
    };
    match format {
        Format::Zip => {
            let mut zip = zip_open(archive)?;
            for i in 0..zip.len() {
                if stop.load(Relaxed) {
                    return Err(stopped());
                }
                let file = zip.by_index(i).map_err(io::Error::other)?;
                let Some(path) = file.enclosed_name().map(|p| clean(&p)) else {
                    continue;
                };
                let Some(dest) = target(&path) else {
                    continue;
                };
                if file.is_symlink() {
                    continue;
                }
                if file.is_dir() {
                    std::fs::create_dir_all(&dest)?;
                } else {
                    let (mode, size) = (file.unix_mode(), file.size());
                    room.unpack(file, &dest, mode, Some(size))?;
                }
                if unpacked(&path, &dest, &mut made) {
                    break;
                }
            }
        }
        Format::SevenZ => {
            // shortcut: a member not wanted is still decoded (a solid block needs
            // it); skip whole blocks with none wanted if big 7zs feel slow.
            sevenz_open(archive)?
                .for_each_entries_with_decision(|entry, data| {
                    use sevenz_rust2::EntryDecision::{Continue, Stop};
                    if stop.load(Relaxed) {
                        return Err(stopped().into());
                    }
                    let path = clean(Path::new(entry.name()));
                    let Some(dest) = target(&path) else {
                        return Ok(Continue);
                    };
                    if entry.is_directory() {
                        std::fs::create_dir_all(&dest)?;
                    } else {
                        room.unpack(data, &dest, None, Some(entry.size()))?;
                    }
                    Ok(if unpacked(&path, &dest, &mut made) { Stop } else { Continue })
                })
                .map_err(io::Error::other)?;
        }
        Format::Tar(squeeze) => {
            // Stopped mid-read too: the tar crate passes over what isn't
            // wanted by reading it, a whole file's worth between our checks.
            let read = Budget {
                inner: squeeze.open(archive)?,
                left: u64::MAX,
                stop,
            };
            let mut tar = tar::Archive::new(read);
            for entry in tar.entries()? {
                if stop.load(Relaxed) {
                    return Err(stopped());
                }
                let entry = entry?;
                let kind = entry.header().entry_type();
                if !(kind.is_file() || kind.is_dir()) {
                    continue;
                }
                let path = clean(&entry.path()?);
                let Some(dest) = target(&path) else {
                    continue;
                };
                if kind.is_dir() {
                    std::fs::create_dir_all(&dest)?;
                } else {
                    let mode = entry.header().mode().ok();
                    room.unpack(entry, &dest, mode, None)?;
                }
                if unpacked(&path, &dest, &mut made) {
                    break;
                }
            }
        }
        Format::Single(squeeze) => {
            let path = single_name(archive);
            if let Some(dest) = target(&path) {
                room.unpack(squeeze.open(archive)?, &dest, None, None)?;
                unpacked(&path, &dest, &mut made);
            }
        }
    }
    Ok(made)
}

/// Everything in an archive out into `to`: into a new folder `folder`,
/// or loose (none). An archive holding just a folder of that name has it
/// come out as the new folder, not inside another. What it made.
pub fn unpack(
    archive: &Path,
    to: &Path,
    folder: Option<&str>,
    taken: Taken,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> io::Result<Vec<PathBuf>> {
    let tops = list(archive, Path::new(""), stop, &Arc::default())?;
    let wanted: Vec<PathBuf> = tops.iter().map(|e| member(archive, &e.path)).collect();
    let Some(name) = folder.filter(|name| !lone_folder(&tops, name)) else {
        return extract(archive, &wanted, to, taken, stop, progress);
    };
    // The new folder is all that can clash; inside it is new.
    let at = to.join(name);
    let folder = match (std::fs::symlink_metadata(&at).is_ok(), taken) {
        (false, _) => at,
        (true, Taken::KeepBoth) => ops::free_name(&at, false),
        (true, Taken::Skip) => return Ok(Vec::new()),
        (true, Taken::Replace) => {
            ops::trash(&at)?;
            at
        }
    };
    std::fs::create_dir(&folder)?;
    extract(archive, &wanted, &folder, Taken::KeepBoth, stop, progress)?;
    Ok(vec![folder])
}

/// Whether an archive's top is just one folder named `name`.
fn lone_folder(tops: &[Entry], name: &str) -> bool {
    matches!(tops, [one] if one.dir && one.name == name)
}

/// What `unpack` would land on that's there already, to ask about first.
pub fn clashes(archive: &Path, to: &Path, folder: Option<&str>, stop: &AtomicBool) -> io::Result<Vec<PathBuf>> {
    let tops = list(archive, Path::new(""), stop, &Arc::default())?;
    let names: Vec<String> = match folder {
        Some(name) => vec![name.to_owned()],
        None => tops.iter().map(|e| e.name.clone()).collect(),
    };
    Ok(names
        .into_iter()
        .map(|n| to.join(n))
        .filter(|p| std::fs::symlink_metadata(p).is_ok())
        .collect())
}

/// An archive's name without what marks it as one (`bundle.tar.zst` → `bundle`):
/// what Extract offers to name its folder.
pub fn stem(archive: &Path) -> String {
    let name = ops::name(archive);
    let lower = name.to_lowercase();
    let cut = NAMES
        .iter()
        .filter(|(ext, _)| lower.len() > ext.len() && lower.ends_with(ext))
        .map(|(ext, _)| ext.len())
        .max()
        .unwrap_or(0);
    name[..name.len() - cut].to_owned()
}

/// The items (all in one folder) packed into a new archive at `to`, each
/// under its own name, telling `progress` as bytes go; or, as a single
/// compressed file, the one file. One stopped or failed partway is removed.
/// `to` taken already is an error unless `replace`: then the new one is
/// written aside, and only once it's whole does the old one go to the
/// Trash and the new one take its name.
pub fn create(
    items: &[PathBuf],
    to: &Path,
    format: Format,
    options: &Options,
    replace: bool,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> io::Result<()> {
    let aside = replace.then(|| ops::free_name(&to.with_file_name(format!(".{}.part", ops::name(to))), false));
    let path = aside.as_deref().unwrap_or(to);
    let file = BufWriter::new(File::create_new(path)?);
    let mut result = write(items, file, format, options, stop, progress);
    if let (Ok(()), Some(aside)) = (&result, &aside) {
        result = (|| {
            if std::fs::symlink_metadata(to).is_ok() {
                ops::trash(to)?;
            }
            std::fs::rename(aside, to)
        })();
    }
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

fn write(
    items: &[PathBuf],
    file: BufWriter<File>,
    format: Format,
    options: &Options,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> io::Result<()> {
    let password = options.password.as_ref().map(|p| p.0.as_str()).filter(|p| !p.is_empty());
    let mut all = Vec::new();
    for item in items {
        walk(item, PathBuf::from(ops::name(item)), &mut all)?;
    }
    let total = all.iter().filter(|(_, _, m)| m.is_file()).map(|(_, _, m)| m.len()).sum();
    let mut done = Progress { bytes: 0, total };
    match format {
        Format::Zip => {
            let mut zip = zip::ZipWriter::new(file);
            for (path, name, meta) in &all {
                let name = name.to_string_lossy();
                let mut file_options = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .compression_level(options.level.map(i64::from))
                    .unix_permissions(meta.mode() & 0o777)
                    .large_file(meta.len() >= u32::MAX as u64);
                if let Some(at) = meta.modified().ok().and_then(to_zip_time) {
                    file_options = file_options.last_modified_time(at);
                }
                // A folder holds nothing to hide; a file's data is AES-256.
                let file_options = match password {
                    Some(password) if !meta.is_dir() => file_options.with_aes_encryption(zip::AesMode::Aes256, password),
                    _ => file_options,
                };
                if meta.is_dir() {
                    zip.add_directory(name, file_options).map_err(io::Error::other)?;
                } else if meta.is_symlink() {
                    let target = std::fs::read_link(path)?;
                    zip.add_symlink(name, target.to_string_lossy(), file_options).map_err(io::Error::other)?;
                } else {
                    zip.start_file(name, file_options).map_err(io::Error::other)?;
                    let mut from = Counted {
                        inner: File::open(path)?,
                        stop,
                        done: &mut done,
                        progress: &mut *progress,
                    };
                    io::copy(&mut from, &mut zip)?;
                }
            }
            zip.finish().map_err(io::Error::other)?.flush()
        }
        Format::SevenZ => {
            use sevenz_rust2::{EncoderConfiguration, EncoderMethod, encoder_options};
            let mut sz = sevenz_rust2::ArchiveWriter::new(file).map_err(io::Error::other)?;
            let level = options.level.unwrap_or(6);
            let lzma2 = EncoderConfiguration::new(EncoderMethod::LZMA2)
                .with_options(encoder_options::Lzma2Options::from_level(level).into());
            // Encrypted, its names are too (the header is, by default).
            let methods = match password {
                Some(password) => vec![
                    EncoderConfiguration::new(EncoderMethod::AES256_SHA256)
                        .with_options(encoder_options::AesEncoderOptions::new(password.into()).into()),
                    lzma2,
                ],
                None => vec![lzma2],
            };
            sz.set_content_methods(methods);
            for (path, name, meta) in &all {
                if stop.load(Relaxed) {
                    return Err(stopped());
                }
                // 7z keeps no links that work on Linux: left out.
                if meta.is_symlink() {
                    continue;
                }
                let entry = sevenz_rust2::ArchiveEntry::from_path(path, name.to_string_lossy().into_owned());
                let data = meta
                    .is_file()
                    .then(|| File::open(path))
                    .transpose()?
                    .map(|inner| Counted {
                        inner,
                        stop,
                        done: &mut done,
                        progress: &mut *progress,
                    });
                sz.push_archive_entry(entry, data).map_err(io::Error::other)?;
            }
            sz.finish()?.flush()
        }
        Format::Tar(squeeze) => squeeze.write(file, None, options.level, |out| {
            tar_into(out, &all, stop, &mut done, progress)?;
            Ok(())
        }),
        Format::Single(squeeze) => {
            let [(path, _, meta)] = all.as_slice() else {
                return Err(io::Error::other("only a single file is compressed alone"));
            };
            if !meta.is_file() {
                return Err(io::Error::other("only a single file is compressed alone"));
            }
            squeeze.write(file, Some(meta.len()), options.level, |out| {
                let mut from = Counted {
                    inner: File::open(path)?,
                    stop,
                    done: &mut done,
                    progress,
                };
                io::copy(&mut from, out)?;
                Ok(())
            })
        }
    }
}

/// How many files the items hold, and their size: what Compress packs.
pub fn count(items: &[PathBuf]) -> io::Result<(u64, u64)> {
    let mut all = Vec::new();
    for item in items {
        walk(item, PathBuf::from(ops::name(item)), &mut all)?;
    }
    let files = all.iter().filter(|(_, _, m)| m.is_file());
    Ok((files.clone().count() as u64, files.map(|(_, _, m)| m.len()).sum()))
}

/// Every file, folder and link under `path`, by its name in the archive,
/// a folder before what's in it. Sockets and the like are left out.
fn walk(path: &Path, name: PathBuf, all: &mut Vec<(PathBuf, PathBuf, Metadata)>) -> io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    let kind = meta.file_type();
    if !(kind.is_file() || kind.is_dir() || kind.is_symlink()) {
        return Ok(());
    }
    all.push((path.to_owned(), name.clone(), meta));
    if kind.is_dir() {
        for child in std::fs::read_dir(path)? {
            let child = child?;
            walk(&child.path(), name.join(child.file_name()), all)?;
        }
    }
    Ok(())
}

/// A tar of `all` written into `out`, which comes back to be finished.
fn tar_into<W: Write>(
    out: W,
    all: &[(PathBuf, PathBuf, Metadata)],
    stop: &AtomicBool,
    done: &mut Progress,
    progress: &mut dyn FnMut(Progress),
) -> io::Result<W> {
    let mut tar = tar::Builder::new(out);
    tar.follow_symlinks(false);
    for (path, name, meta) in all {
        if stop.load(Relaxed) {
            return Err(stopped());
        }
        tar.append_path_with_name(path, name)?;
        if meta.is_file() {
            done.bytes += meta.len();
            progress(done.clone());
        }
    }
    tar.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Never set: the tests' listings run to the end.
    static GO: AtomicBool = AtomicBool::new(false);

    /// A folder of test files, made fresh.
    fn sandbox(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cabin-archive-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/docs/deep")).unwrap();
        std::fs::write(dir.join("src/docs/a.txt"), "alpha").unwrap();
        std::fs::write(dir.join("src/docs/deep/b.txt"), "beta".repeat(1000)).unwrap();
        std::fs::write(dir.join("src/top.md"), "# top").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", dir.join("src/docs/link")).unwrap();
        dir
    }

    fn names(entries: &[Entry]) -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = entries.iter().map(|e| (e.name.clone(), e.dir)).collect();
        out.sort();
        out
    }

    /// A tar written block by block, for headers the tar crate won't write.
    fn block(name: &str, kind: u8, size: u64) -> [u8; 512] {
        let mut header = tar::Header::new_ustar();
        header.set_path(name).unwrap();
        header.set_size(size);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::new(kind));
        header.set_cksum();
        *header.as_bytes()
    }

    fn data(bytes: &[u8]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        out.resize(bytes.len().div_ceil(512) * 512, 0);
        out
    }

    #[test]
    fn a_member_path_splits_into_its_archive() {
        let dir = sandbox("split");
        let zip = dir.join("photos.zip");
        std::fs::write(&zip, "not read").unwrap();
        assert_eq!(split(&zip.join("2024/a.jpg")), Some((zip.clone(), PathBuf::from("2024/a.jpg"))));
        assert_eq!(split(&dir.join("src/top.md")), None, "a real file is no member");
        assert_eq!(split(&zip), None, "nor is the archive itself");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn xz_in_small_blocks_is_read_on_several_threads() {
        let dir = sandbox("xzmt");
        let tar_bytes = {
            let mut out = tar::Builder::new(Vec::new());
            for (i, text) in ["alpha", "beta"].iter().enumerate() {
                // Enough for several blocks: the writer makes none smaller
                // than its dictionary (1 MiB at preset 1).
                let body = text.repeat(500_000);
                let mut header = tar::Header::new_gnu();
                header.set_size(body.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                out.append_data(&mut header, format!("docs/{i}.txt"), body.as_bytes()).unwrap();
            }
            out.into_inner().unwrap()
        };
        let write = |name: &str, block: u64| {
            let path = dir.join(name);
            let mut options = lzma_rust2::XzOptions::with_preset(1);
            options.set_block_size(std::num::NonZeroU64::new(block));
            let mut z = lzma_rust2::XzWriterMt::new(File::create(&path).unwrap(), options, 2).unwrap();
            z.write_all(&tar_bytes).unwrap();
            z.finish().unwrap();
            path
        };
        let blocks = write("blocks.tar.xz", 64 << 10);
        let one = write("one.tar.xz", 64 << 20);
        assert!(xz_parallel(&mut File::open(&blocks).unwrap()), "several sane blocks, one stream");
        assert!(!xz_parallel(&mut File::open(&one).unwrap()), "one block: nothing to share");
        // Read either way, the same listing; and a file from it extracted
        // (from the listing kept by then) comes out whole.
        for archive in [&blocks, &one] {
            let docs = list(archive, Path::new("docs"), &GO, &Arc::default()).unwrap();
            assert_eq!(names(&docs), [("0.txt".to_owned(), false), ("1.txt".to_owned(), false)]);
            let out = dir.join(format!("out-{}", ops::name(archive)));
            std::fs::create_dir_all(&out).unwrap();
            extract(archive, &[PathBuf::from("docs/1.txt")], &out, Taken::KeepBoth, &GO, &mut |_| {}).unwrap();
            assert_eq!(std::fs::read_to_string(out.join("1.txt")).unwrap(), "beta".repeat(500_000));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn listings_are_kept_until_the_archive_changes() {
        let dir = sandbox("kept");
        let tar = dir.join("kept.tar");
        let write = |files: &[(&str, &str)]| {
            let mut out = tar::Builder::new(File::create(&tar).unwrap());
            for (name, text) in files {
                let mut header = tar::Header::new_gnu();
                header.set_size(text.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                out.append_data(&mut header, name, text.as_bytes()).unwrap();
            }
            out.finish().unwrap();
        };
        write(&[("docs/a.txt", "alpha"), ("top.md", "x")]);
        let top = list(&tar, Path::new(""), &GO, &Arc::default()).unwrap();
        assert_eq!(names(&top), [("docs".to_owned(), true), ("top.md".to_owned(), false)]);
        assert_eq!(top.iter().find(|e| e.dir).unwrap().size, 5, "a folder named only by its files, as big as they are");
        // Kept: a folder read from its own rows; the totals with it.
        let db = open_db().unwrap();
        let id = known(&db, &tar, stamp_of(&tar).unwrap()).expect("kept");
        let docs = children(&db, id, &tar, Path::new("docs")).unwrap();
        assert_eq!(names(&docs), [("a.txt".to_owned(), false)]);
        assert_eq!(docs[0].path, tar.join("docs/a.txt"));
        assert_eq!(summary(&tar, &GO).unwrap(), (2, 6));
        // Changed: no longer answered from what was kept; listed afresh.
        std::thread::sleep(Duration::from_millis(20));
        write(&[("docs/a.txt", "alpha"), ("top.md", "x"), ("b.txt", "beta")]);
        assert!(known(&db, &tar, stamp_of(&tar).unwrap()).is_none());
        assert_eq!(list(&tar, Path::new(""), &GO, &Arc::default()).unwrap().len(), 3);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_pick_the_longest_fit() {
        let of = |name: &str| Format::of(Path::new(name));
        assert_eq!(of("a.tar.gz"), Some(Format::Tar(Squeeze::Gz)));
        assert_eq!(of("a.TGZ"), Some(Format::Tar(Squeeze::Gz)));
        assert_eq!(of("notes.txt.gz"), Some(Format::Single(Squeeze::Gz)));
        assert_eq!(of("pkg-1.0-py3-none-any.whl"), Some(Format::Zip));
        assert_eq!(of("a.tar.br"), Some(Format::Tar(Squeeze::Br)));
        assert_eq!(of(".gz"), None);
        assert_eq!(of("notes.txt"), None);
        for format in Format::MADE.into_iter().chain(Format::SINGLE) {
            assert_eq!(of(&format!("x.{}", format.extension())), Some(format));
        }
    }

    #[test]
    fn every_format_makes_lists_and_unpacks() {
        let stop = AtomicBool::new(false);
        for format in Format::MADE {
            let dir = sandbox(&format.extension());
            let archive = dir.join(format!("out.{}", format.extension()));
            let items = [dir.join("src/docs"), dir.join("src/top.md")];
            create(&items, &archive, format, &Options::default(), false, &stop, &mut |_| {}).unwrap();

            let top = list(&archive, Path::new(""), &GO, &Arc::default()).unwrap();
            assert_eq!(names(&top), [("docs".into(), true), ("top.md".into(), false)], "{format:?}");
            // Sizes unpacked: a folder holds all under it (links' own sizes count in tars).
            let docs_size = top.iter().find(|e| e.name == "docs").unwrap().size;
            assert!(docs_size >= 4005, "{format:?}: {docs_size}");
            // a.txt, b.txt, top.md, and the link but in a 7z (which keeps no links).
            let files = if format == Format::SevenZ { 3 } else { 4 };
            assert_eq!(summary(&archive, &GO).unwrap(), (files, docs_size + 5), "{format:?}");
            let docs = list(&archive, Path::new("docs"), &GO, &Arc::default()).unwrap();
            let mut expect: Vec<(String, bool)> = vec![("a.txt".into(), false), ("deep".into(), true)];
            if format != Format::SevenZ {
                expect.push(("link".into(), false));
            }
            assert_eq!(names(&docs), expect, "{format:?}");
            let a = docs.iter().find(|e| e.name == "a.txt").unwrap();
            assert_eq!(a.size, 5, "{format:?}");
            assert_eq!(member(&archive, &a.path), Path::new("docs/a.txt"));

            // One file, then a folder: only those come out, links never.
            let out = dir.join("out");
            std::fs::create_dir(&out).unwrap();
            let made = extract(&archive, &[PathBuf::from("docs/deep/b.txt")], &out, Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
            assert_eq!(made, [out.join("b.txt")], "{format:?}");
            assert_eq!(std::fs::read_to_string(out.join("b.txt")).unwrap(), "beta".repeat(1000));
            let made = extract(&archive, &[PathBuf::from("docs")], &out, Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
            assert_eq!(made, [out.join("docs")], "{format:?}");
            assert_eq!(std::fs::read_to_string(out.join("docs/a.txt")).unwrap(), "alpha");
            assert!(out.join("docs/deep/b.txt").is_file(), "{format:?}");
            assert!(std::fs::symlink_metadata(out.join("docs/link")).is_err(), "{format:?}: no links");
            // Taken already: a free name beside it.
            let made = extract(&archive, &[PathBuf::from("top.md")], &out, Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
            let again = extract(&archive, &[PathBuf::from("top.md")], &out, Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
            assert_ne!(made, again, "{format:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn one_file_compresses_alone_and_tells_its_size() {
        let stop = AtomicBool::new(false);
        let dir = sandbox("single-made");
        let file = dir.join("src/docs/deep/b.txt");
        for format in Format::SINGLE {
            let archive = dir.join(format!("b.txt.{}", format.extension()));
            create(std::slice::from_ref(&file), &archive, format, &Options::default(), false, &stop, &mut |_| {}).unwrap();
            let top = list(&archive, Path::new(""), &GO, &Arc::default()).unwrap();
            assert_eq!(names(&top), [("b.txt".into(), false)], "{format:?}");
            // gzip, zstd, lz4 and xz keep the size; bzip2 and brotli don't.
            let kept = !matches!(format, Format::Single(Squeeze::Bz2 | Squeeze::Br));
            assert_eq!(top[0].size, if kept { 4000 } else { 0 }, "{format:?}");
            let out = dir.join(format!("out-{}", format.extension()));
            std::fs::create_dir(&out).unwrap();
            let made = extract(&archive, &[PathBuf::from("b.txt")], &out, Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
            assert_eq!(std::fs::read_to_string(&made[0]).unwrap(), "beta".repeat(1000), "{format:?}");
        }
        // A folder, or two files, aren't compressed alone.
        let folder = dir.join("docs.gz");
        assert!(create(&[dir.join("src/docs")], &folder, Format::SINGLE[0], &Options::default(), false, &stop, &mut |_| {}).is_err());
        assert!(!folder.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unpacking_goes_into_a_new_folder_or_loose() {
        let stop = AtomicBool::new(false);
        let dir = sandbox("unpack");
        let several = dir.join("several.tar.gz");
        let items = [dir.join("src/docs"), dir.join("src/top.md")];
        create(&items, &several, Format::Tar(Squeeze::Gz), &Options::default(), false, &stop, &mut |_| {}).unwrap();
        // Into a new folder; again, beside it under a free name, not merged.
        let made = unpack(&several, &dir, Some("several"), Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
        assert_eq!(made, [dir.join("several")]);
        assert!(dir.join("several/docs/deep/b.txt").is_file());
        assert!(dir.join("several/top.md").is_file());
        let again = unpack(&several, &dir, Some("several"), Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
        assert_eq!(again, [dir.join("several (2)")]);
        // Asked about first: the folder that's there.
        assert_eq!(clashes(&several, &dir, Some("several"), &stop).unwrap(), [dir.join("several")]);
        // Skipped, nothing; replaced, the old one goes (to a trash on this disk).
        assert!(unpack(&several, &dir, Some("several"), Taken::Skip, &stop, &mut |_| {}).unwrap().is_empty());
        // Loose: its top-level names, each a clash of its own.
        let out = dir.join("out");
        std::fs::create_dir(&out).unwrap();
        let loose = unpack(&several, &out, None, Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
        assert_eq!(loose.len(), 2);
        assert!(out.join("docs/a.txt").is_file() && out.join("top.md").is_file());
        assert_eq!(clashes(&several, &out, None, &stop).unwrap().len(), 2);
        assert!(unpack(&several, &out, None, Taken::Skip, &stop, &mut |_| {}).unwrap().is_empty());
        // An archive holding just a folder of the new folder's name: it comes out as is.
        let one = dir.join("docs.zip");
        create(&[dir.join("src/docs")], &one, Format::Zip, &Options::default(), false, &stop, &mut |_| {}).unwrap();
        let lone = dir.join("lone");
        std::fs::create_dir(&lone).unwrap();
        assert_eq!(unpack(&one, &lone, Some("docs"), Taken::KeepBoth, &stop, &mut |_| {}).unwrap(), [lone.join("docs")]);
        assert!(lone.join("docs/a.txt").is_file());
        assert_eq!(stem(Path::new("bundle.tar.zst")), "bundle");
        assert_eq!(stem(Path::new("Pkg-1.0.WHL")), "Pkg-1.0");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn levels_and_passwords_make_archives_that_open() {
        let stop = AtomicBool::new(false);
        let dir = sandbox("options");
        let items = [dir.join("src/docs")];
        for format in Format::MADE.into_iter().chain([Format::Single(Squeeze::Gz)]) {
            let Some((low, high, _)) = format.levels() else {
                continue;
            };
            for level in [low, high] {
                let archive = dir.join(format!("l{level}.{}", format.extension()));
                let items: &[PathBuf] = if matches!(format, Format::Single(_)) { &[dir.join("src/top.md")] } else { &items };
                let options = Options { level: Some(level), password: None };
                create(items, &archive, format, &options, false, &stop, &mut |_| {}).unwrap();
                assert!(!list(&archive, Path::new(""), &GO, &Arc::default()).unwrap().is_empty(), "{format:?} {level}");
            }
        }
        // A zip with a password: the names show, the data needs it.
        let locked = dir.join("locked.zip");
        let options = Options { level: None, password: Some(Secret("hunter2".into())) };
        create(&items, &locked, Format::Zip, &options, false, &stop, &mut |_| {}).unwrap();
        assert!(list(&locked, Path::new("docs"), &GO, &Arc::default()).is_ok());
        let mut zip = zip_open(&locked).unwrap();
        let i = zip.index_for_name("docs/a.txt").unwrap();
        assert!(zip.by_index(i).is_err());
        let mut text = String::new();
        zip.by_index_decrypt(i, b"hunter2").unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "alpha");
        // A 7z with one: its names are hidden too.
        let locked = dir.join("locked.7z");
        create(&items, &locked, Format::SevenZ, &options, false, &stop, &mut |_| {}).unwrap();
        assert!(list(&locked, Path::new(""), &GO, &Arc::default()).is_err());
        assert!(format!("{:?}", options).contains("Secret(..)") && !format!("{options:?}").contains("hunter2"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replacing_keeps_the_old_one_until_the_new_one_is_whole() {
        let stop = AtomicBool::new(false);
        let dir = sandbox("replace");
        let to = dir.join("mine.zip");
        std::fs::write(&to, "old").unwrap();
        // Failing (stopped) leaves the old one, and no part file.
        let stopped = AtomicBool::new(true);
        assert!(create(&[dir.join("src")], &to, Format::Zip, &Options::default(), true, &stopped, &mut |_| {}).is_err());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "old");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        // Whole: it takes the name, the old one gone (to the Trash).
        create(&[dir.join("src")], &to, Format::Zip, &Options::default(), true, &stop, &mut |_| {}).unwrap();
        assert!(!list(&to, Path::new(""), &GO, &Arc::default()).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offered_names_follow_what_comes_back() {
        let zip = Format::Zip;
        let alone = Format::Single(Squeeze::Zst);
        assert_eq!(zip.offered_name(&["report.csv"], true), "report");
        assert_eq!(alone.offered_name(&["report.csv"], true), "report.csv");
        assert_eq!(zip.offered_name(&["exports"], false), "exports");
        assert_eq!(zip.offered_name(&[".bashrc"], true), ".bashrc");
        assert_eq!(zip.offered_name(&["a", "b"], false), "Archive");
        assert_eq!(Format::choices(false).len(), 8);
        assert_eq!(Format::choices(true), Format::MADE);
    }

    #[test]
    fn a_single_compressed_file_holds_itself() {
        let dir = sandbox("single");
        let archive = dir.join("notes.txt.gz");
        let mut gz = flate2::write::GzEncoder::new(File::create(&archive).unwrap(), flate2::Compression::default());
        gz.write_all(b"hello").unwrap();
        gz.finish().unwrap();
        let top = list(&archive, Path::new(""), &GO, &Arc::default()).unwrap();
        assert_eq!(names(&top), [("notes.txt".into(), false)]);
        assert_eq!(top[0].size, 5);
        let stop = AtomicBool::new(false);
        let made = extract(&archive, &[PathBuf::from("notes.txt")], &dir, Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
        assert_eq!(std::fs::read_to_string(&made[0]).unwrap(), "hello");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_huge_tar_name_record_is_refused_unread() {
        let dir = sandbox("longname");
        // A GNU long-name record claiming 1 GiB, all zeros: tiny under zstd.
        let archive = dir.join("bomb.tar.zst");
        let mut z = zstd::stream::write::Encoder::new(File::create(&archive).unwrap(), 3).unwrap();
        z.write_all(&block("././@LongLink", b'L', 1 << 30)).unwrap();
        io::copy(&mut io::repeat(0).take(1 << 30), &mut z).unwrap();
        z.finish().unwrap();
        assert!(std::fs::metadata(&archive).unwrap().len() < 1 << 20);
        let err = list(&archive, Path::new(""), &GO, &Arc::default()).unwrap_err();
        assert!(err.to_string().contains("too large"), "{err}");
        let stop = AtomicBool::new(false);
        assert!(extract(&archive, &[PathBuf::from("x")], &dir, Taken::KeepBoth, &stop, &mut |_| {}).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tar_records_before_a_member_are_kept_to() {
        let dir = sandbox("pax");
        // A pax size over the header's 0, then a long name, then a plain member:
        // listed with their real names and sizes, and the walk keeps its place.
        let mut tar = Vec::new();
        // Each record's length counts its own digits, space and newline.
        let pax = b"13 size=5000\n20 path=renamed.bin\n";
        tar.extend(block("PaxHeader", b'x', pax.len() as u64));
        tar.extend(data(pax));
        tar.extend(block("short", b'0', 0));
        tar.extend(data(&[7; 5000]));
        let long = format!("{}/name.txt", "deep".repeat(40));
        tar.extend(block("././@LongLink", b'L', long.len() as u64 + 1));
        tar.extend(data(format!("{long}\0").as_bytes()));
        tar.extend(block("cut", b'0', 3));
        tar.extend(data(b"abc"));
        tar.extend(block("after.txt", b'0', 2));
        tar.extend(data(b"ok"));
        tar.extend([0; 1024]);
        for (name, bytes) in [("records.tar", tar.clone()), ("records.tar.gz", {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            gz.write_all(&tar).unwrap();
            gz.finish().unwrap()
        })] {
            let archive = dir.join(name);
            std::fs::write(&archive, bytes).unwrap();
            let top = list(&archive, Path::new(""), &GO, &Arc::default()).unwrap();
            let size = |n: &str| top.iter().find(|e| e.name == n).map(|e| e.size);
            assert_eq!(size("renamed.bin"), Some(5000), "{name}");
            assert_eq!(size("after.txt"), Some(2), "{name}");
            let deep = list(&archive, Path::new(&"deep".repeat(40)), &GO, &Arc::default()).unwrap();
            assert_eq!(names(&deep), [("name.txt".into(), false)], "{name}");
            // And the tar crate, unpacking, reads it the same.
            let stop = AtomicBool::new(false);
            let made = extract(&archive, &[PathBuf::from("after.txt")], &dir, Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
            assert_eq!(std::fs::read(&made[0]).unwrap(), b"ok", "{name}");
            std::fs::remove_file(&made[0]).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_listing_stops_when_told() {
        let dir = sandbox("stop-list");
        let archive = dir.join("a.tar.gz");
        let stop = AtomicBool::new(false);
        create(&[dir.join("src")], &archive, Format::Tar(Squeeze::Gz), &Options::default(), false, &stop, &mut |_| {}).unwrap();
        stop.store(true, Relaxed);
        assert!(list(&archive, Path::new(""), &stop, &Arc::default()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unpacking_holds_a_member_to_its_word_and_the_disk() {
        let stop = AtomicBool::new(false);
        let mut progress = |_: Progress| {};
        let dir = sandbox("room");
        let dest = dir.join("out.bin");
        let mut room = Room {
            left: 100,
            stop: &stop,
            done: Progress::default(),
            progress: &mut progress,
        };
        let err = room.unpack(&[1u8; 10][..], &dest, None, Some(5)).unwrap_err();
        assert!(err.to_string().contains("larger than it says"), "{err}");
        assert!(!dest.exists());
        let err = room.unpack(&[1u8; 200][..], &dest, None, None).unwrap_err();
        assert!(err.to_string().contains("fill the disk"), "{err}");
        room.unpack(&[1u8; 50][..], &dest, None, Some(50)).unwrap();
        assert_eq!(room.left, 50);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decoders_refuse_what_would_take_the_memory() {
        // Brotli: the first byte's window bits; 0x11 asks for a large window.
        assert!(large_window(0x11));
        let mut br = brotli::CompressorWriter::new(Vec::new(), 4096, 9, 22);
        br.write_all(b"hello").unwrap();
        assert!(!large_window(br.into_inner()[0]));
        let dir = sandbox("window");
        let archive = dir.join("big.br");
        std::fs::write(&archive, [0x11, 0, 0, 0]).unwrap();
        let stop = AtomicBool::new(false);
        let err = extract(&archive, &[PathBuf::from("big")], &dir, Taken::KeepBoth, &stop, &mut |_| {}).unwrap_err();
        assert!(err.to_string().contains("window"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_taken_name_is_never_replaced() {
        let dir = sandbox("taken");
        let to = dir.join("mine.zip");
        std::fs::write(&to, "keep me").unwrap();
        let stop = AtomicBool::new(false);
        assert!(create(&[dir.join("src")], &to, Format::Zip, &Options::default(), false, &stop, &mut |_| {}).is_err());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "keep me");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ours read by the usual tools, and theirs by us.
    #[test]
    #[ignore = "needs tar, gzip, zstd, xz, bzip2, lz4, brotli, zip, 7zz and bsdtar on PATH"]
    fn the_usual_tools_agree() {
        let sh = |script: &str, dir: &Path| {
            let out = std::process::Command::new("sh").arg("-c").arg(script).current_dir(dir).output().unwrap();
            assert!(out.status.success(), "{script}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let stop = AtomicBool::new(false);
        for format in Format::MADE {
            let dir = sandbox(&format!("tools-{}", format.extension()));
            let ours = dir.join(format!("ours.{}", format.extension()));
            create(&[dir.join("src/docs")], &ours, format, &Options::default(), false, &stop, &mut |_| {}).unwrap();
            let read = match format {
                Format::Zip => "unzip -l ours.zip",
                Format::SevenZ => "7zz l ours.7z",
                Format::Tar(Squeeze::Lz4) => "lz4 -dc ours.tar.lz4 | tar -tv",
                Format::Tar(Squeeze::Br) => "brotli -dc ours.tar.br | tar -tv",
                _ => &format!("tar -tvaf ours.{}", format.extension()),
            };
            let listed = sh(read, &dir);
            assert!(listed.contains("docs/deep/b.txt"), "{format:?}: {listed}");

            // Theirs, of the same files, as `tar` and friends make them.
            let make = match format {
                Format::Zip => "cd src && zip -qry ../theirs.zip docs",
                Format::SevenZ => "cd src && 7zz a -bso0 ../theirs.7z docs",
                Format::Tar(Squeeze::Lz4) => "tar -C src -c docs | lz4 -q > theirs.tar.lz4",
                Format::Tar(Squeeze::Br) => "tar -C src -c docs | brotli -c > theirs.tar.br",
                _ => &format!("tar -C src -caf theirs.{} docs", format.extension()),
            };
            sh(make, &dir);
            let theirs = dir.join(format!("theirs.{}", format.extension()));
            let deep = list(&theirs, Path::new("docs/deep"), &GO, &Arc::default()).unwrap();
            assert_eq!(names(&deep), [("b.txt".into(), false)], "{format:?}");
            let made = extract(&theirs, &[PathBuf::from("docs/deep/b.txt")], &dir, Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
            assert_eq!(std::fs::read_to_string(&made[0]).unwrap(), "beta".repeat(1000), "{format:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
        // Single files, theirs and ours; and a tar `bsdtar` writes with "./"
        // before each name, and GNU tar's pax and long names.
        let dir = sandbox("tools-single");
        sh("for z in gzip zstd xz bzip2 lz4 brotli; do $z -kq src/top.md 2>/dev/null || $z -k src/top.md; done", &dir);
        for ext in ["gz", "zst", "xz", "bz2", "lz4", "br"] {
            let one = dir.join(format!("src/top.md.{ext}"));
            let made = extract(&one, &[PathBuf::from("top.md")], &dir, Taken::KeepBoth, &stop, &mut |_| {}).unwrap();
            assert_eq!(std::fs::read_to_string(&made[0]).unwrap(), "# top", "{ext}");
            std::fs::remove_file(&made[0]).unwrap();
        }
        for format in Format::SINGLE {
            let ours = dir.join(format!("b.txt.{}", format.extension()));
            create(&[dir.join("src/docs/deep/b.txt")], &ours, format, &Options::default(), false, &stop, &mut |_| {}).unwrap();
            let tool = match format {
                Format::Single(Squeeze::Gz) => "gzip",
                Format::Single(Squeeze::Zst) => "zstd",
                Format::Single(Squeeze::Xz) => "xz",
                Format::Single(Squeeze::Bz2) => "bzip2",
                Format::Single(Squeeze::Lz4) => "lz4",
                _ => "brotli",
            };
            let out = sh(&format!("{tool} -dc b.txt.{}", format.extension()), &dir);
            assert_eq!(out, "beta".repeat(1000), "{format:?}");
        }
        // Password-protected: 7-Zip opens ours with it, and not without.
        let options = Options { level: None, password: Some(Secret("hunter2".into())) };
        for format in [Format::Zip, Format::SevenZ] {
            let locked = dir.join(format!("locked.{}", format.extension()));
            create(&[dir.join("src/docs")], &locked, format, &options, false, &stop, &mut |_| {}).unwrap();
            sh(&format!("7zz t -phunter2 locked.{}", format.extension()), &dir);
            let wrong = std::process::Command::new("7zz")
                .args(["t", "-pwrong", &format!("locked.{}", format.extension())])
                .current_dir(&dir)
                .output()
                .unwrap();
            assert!(!wrong.status.success(), "{format:?} opened with the wrong password");
        }
        sh("bsdtar -C src -czf dotted.tar.gz .", &dir);
        let top = list(&dir.join("dotted.tar.gz"), Path::new(""), &GO, &Arc::default()).unwrap();
        assert!(names(&top).contains(&("docs".into(), true)), "{:?}", names(&top));
        let long = format!("src/{}", "long".repeat(60));
        sh(&format!("mkdir -p {long} && echo hi > {long}/x.txt && tar --format=gnu -cf gnu.tar src && tar --format=pax -cf pax.tar src"), &dir);
        for name in ["gnu.tar", "pax.tar"] {
            let inner = list(&dir.join(name), Path::new(&long), &GO, &Arc::default()).unwrap();
            assert_eq!(names(&inner), [("x.txt".into(), false)], "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paths_cannot_climb_out() {
        assert_eq!(clean(Path::new("../../etc/passwd")), Path::new("etc/passwd"));
        assert_eq!(clean(Path::new("/abs/./x")), Path::new("abs/x"));
    }

    #[test]
    fn a_stopped_archive_is_removed() {
        let dir = sandbox("stop");
        let stop = AtomicBool::new(true);
        for format in Format::MADE {
            let archive = dir.join(format!("out.{}", format.extension()));
            assert!(create(&[dir.join("src")], &archive, format, &Options::default(), false, &stop, &mut |_| {}).is_err(), "{format:?}");
            assert!(!archive.exists(), "{format:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
