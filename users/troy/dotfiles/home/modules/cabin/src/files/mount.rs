// SPDX-License-Identifier: GPL-3.0-only

//! Disk images mounted by udisks2, as GNOME's Disk Image Mounter does:
//! `.iso`, `.img` and `.raw`, and SquashFS (`.squashfs`, `.sqfs`, `.snap`,
//! and the image inside an AppImage, found past its ELF part). A loop
//! device over the file (read-only unless asked), then its filesystem, or
//! each partition's, mounted where udisks puts them (`/run/media/$USER/…`;
//! it takes no other place from a user). No root and nothing to install:
//! udisks's polkit rules let the person at the machine do this.
//!
//! Mounted read-only and with `nosuid,nodev` (udisks's own), a hostile
//! image still meets the kernel's filesystem code, as in any file manager.

use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::Duration,
};

use zbus::zvariant::{Fd, OwnedObjectPath, OwnedValue, Value};

const UDISKS: &str = "org.freedesktop.UDisks2";

/// What sort of image a file is, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Iso,
    /// A raw disk image (`.img`, `.raw`): partitioned or not, writable if asked.
    Disk,
    Squash,
    Snap,
    AppImage,
}

impl Kind {
    pub fn of(path: &Path) -> Option<Kind> {
        let ext = path.extension()?.to_str()?.to_lowercase();
        Some(match ext.as_str() {
            "iso" => Kind::Iso,
            "img" | "raw" => Kind::Disk,
            "squashfs" | "sqfs" => Kind::Squash,
            "snap" => Kind::Snap,
            "appimage" => Kind::AppImage,
            _ => return None,
        })
    }

    /// Whether its filesystems can be written at all (ISO 9660 and SquashFS can't).
    pub fn writable(self) -> bool {
        self == Kind::Disk
    }

    /// Whether opening it mounts it: not a snap or an AppImage, which are run.
    pub fn mounts_on_open(self) -> bool {
        !matches!(self, Kind::Snap | Kind::AppImage)
    }

    pub fn describe(self) -> &'static str {
        match self {
            Kind::Iso => "Disc image",
            Kind::Disk => "Raw disk image",
            Kind::Squash => "SquashFS image",
            Kind::Snap => "Snap package",
            Kind::AppImage => "AppImage",
        }
    }
}

/// A filesystem udisks found in an image: on the whole of it, or a partition.
#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    object: OwnedObjectPath,
    /// Its partition's number; none for the whole image.
    pub number: Option<u32>,
    /// The partition's name, or the filesystem's label.
    pub name: String,
    /// The filesystem, as people know it ("FAT32", "ext4", "ISO 9660").
    pub fs: String,
    pub size: u64,
    pub mounted: Vec<PathBuf>,
}

/// An image as a loop device, and the filesystems on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Loop {
    pub image: PathBuf,
    object: OwnedObjectPath,
    pub read_only: bool,
    pub volumes: Vec<Volume>,
}

impl Loop {
    /// Where its filesystems are mounted, if any are.
    pub fn mounts(&self) -> Vec<PathBuf> {
        self.volumes.iter().flat_map(|v| v.mounted.clone()).collect()
    }

    /// What a one-click mount mounts: the filesystem on the whole image if
    /// there is one (an ISO, a hybrid one with partitions too), else every
    /// partition with one.
    pub fn everything(&self) -> Vec<Option<u32>> {
        if self.volumes.iter().any(|v| v.number.is_none()) {
            vec![None]
        } else {
            self.volumes.iter().map(|v| v.number).collect()
        }
    }
}

fn failed(err: impl std::fmt::Display) -> String {
    // udisks's errors carry their D-Bus name first; the sentence is what helps.
    let text = err.to_string();
    text.rsplit_once(": ").map_or(text.clone(), |(_, said)| said.to_owned())
}

async fn system() -> Result<zbus::Connection, String> {
    zbus::Connection::system().await.map_err(failed)
}

async fn proxy<'a>(conn: &zbus::Connection, path: &'a OwnedObjectPath, iface: &'static str) -> Result<zbus::Proxy<'a>, String> {
    zbus::Proxy::new(conn, UDISKS, path.as_ref(), iface).await.map_err(failed)
}

/// No password dialogs: udisks lets the person at the machine do all this.
fn quietly() -> HashMap<&'static str, Value<'static>> {
    HashMap::from([("auth.no_user_interaction", Value::from(true))])
}

/// The image's loop device set up (read-only unless `writable`), and once
/// udisks has looked in it, the filesystems it found. None found: the
/// loop device goes again and that's the error.
pub async fn attach(image: &Path, writable: bool) -> Result<Loop, String> {
    let kind = Kind::of(image).ok_or("not a disk image")?;
    let conn = system().await?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(writable && kind.writable())
        .open(image)
        .map_err(failed)?;
    let mut options = quietly();
    options.insert("read-only", Value::from(!(writable && kind.writable())));
    if kind == Kind::AppImage {
        options.insert("offset", Value::from(appimage_offset(image).map_err(failed)?));
    }
    let manager = zbus::Proxy::new(&conn, UDISKS, "/org/freedesktop/UDisks2/Manager", "org.freedesktop.UDisks2.Manager")
        .await
        .map_err(failed)?;
    let fd = Fd::from(std::os::fd::OwnedFd::from(file));
    let object: OwnedObjectPath = manager.call("LoopSetup", &(fd, options)).await.map_err(failed)?;
    // udisks looks in it in the background: wait for what it finds to settle.
    let mut found: Option<Loop> = None;
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let now = describe(&conn, &object).await?;
        if now.as_ref().is_some_and(|l| !l.volumes.is_empty()) && now == found {
            break;
        }
        found = now;
    }
    match found.filter(|l| !l.volumes.is_empty()) {
        Some(found) => Ok(found),
        None => {
            let _ = delete(&conn, &object).await;
            Err("No filesystem in it that can be mounted".into())
        }
    }
}

/// These volumes of a loop device mounted; where they went. The loop then
/// lets itself go once the last of them is unmounted.
pub async fn mount(lo: &Loop, numbers: &[Option<u32>]) -> Result<Vec<PathBuf>, String> {
    let conn = system().await?;
    let mut places = Vec::new();
    for volume in lo.volumes.iter().filter(|v| numbers.contains(&v.number)) {
        if let Some(place) = volume.mounted.first() {
            places.push(place.clone());
            continue;
        }
        let fs = proxy(&conn, &volume.object, "org.freedesktop.UDisks2.Filesystem").await?;
        let place: String = fs.call("Mount", &(quietly(),)).await.map_err(failed)?;
        places.push(PathBuf::from(place));
    }
    if !places.is_empty() {
        let loop_device = proxy(&conn, &lo.object, "org.freedesktop.UDisks2.Loop").await?;
        let _: Result<(), _> = loop_device.call("SetAutoclear", &(true, quietly())).await;
    }
    Ok(places)
}

/// Everything of a loop device unmounted, and the device let go.
pub async fn detach(lo: &Loop) -> Result<(), String> {
    let conn = system().await?;
    for volume in lo.volumes.iter().filter(|v| !v.mounted.is_empty()) {
        let fs = proxy(&conn, &volume.object, "org.freedesktop.UDisks2.Filesystem").await?;
        let () = fs.call("Unmount", &(quietly(),)).await.map_err(failed)?;
    }
    // Gone already if it let itself go (autoclear).
    let _ = delete(&conn, &lo.object).await;
    Ok(())
}

async fn delete(conn: &zbus::Connection, object: &OwnedObjectPath) -> Result<(), String> {
    let loop_device = proxy(conn, object, "org.freedesktop.UDisks2.Loop").await?;
    loop_device.call("Delete", &(quietly(),)).await.map_err(failed)
}

type Objects = HashMap<OwnedObjectPath, HashMap<zbus::names::OwnedInterfaceName, HashMap<String, OwnedValue>>>;

async fn objects(conn: &zbus::Connection) -> Result<Objects, String> {
    let manager = zbus::fdo::ObjectManagerProxy::builder(conn)
        .destination(UDISKS)
        .map_err(failed)?
        .path("/org/freedesktop/UDisks2")
        .map_err(failed)?
        .build()
        .await
        .map_err(failed)?;
    manager.get_managed_objects().await.map_err(failed)
}

/// The images set up as loop devices now, with their filesystems.
pub async fn loops() -> Result<Vec<Loop>, String> {
    let conn = system().await?;
    let all = objects(&conn).await?;
    Ok(all
        .iter()
        .filter(|(_, ifaces)| has(ifaces, "org.freedesktop.UDisks2.Loop"))
        .filter_map(|(object, _)| read_loop(&all, object))
        .collect())
}

async fn describe(conn: &zbus::Connection, object: &OwnedObjectPath) -> Result<Option<Loop>, String> {
    Ok(read_loop(&objects(conn).await?, object))
}

type Ifaces = HashMap<zbus::names::OwnedInterfaceName, HashMap<String, OwnedValue>>;

fn has(ifaces: &Ifaces, iface: &str) -> bool {
    ifaces.keys().any(|k| k.as_str() == iface)
}

fn prop<'a>(ifaces: &'a Ifaces, iface: &str, name: &str) -> Option<&'a Value<'static>> {
    let (_, props) = ifaces.iter().find(|(k, _)| k.as_str() == iface)?;
    props.get(name).map(|v| &**v)
}

fn bytes(value: Option<&Value>) -> Vec<u8> {
    match value {
        Some(Value::Array(items)) => items.iter().filter_map(|v| if let Value::U8(b) = v { Some(*b) } else { None }).collect(),
        _ => Vec::new(),
    }
}

/// A NUL-ended path udisks gives as bytes.
fn path_of(raw: Vec<u8>) -> PathBuf {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    PathBuf::from(std::ffi::OsStr::from_bytes(&raw[..end]))
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::Str(s)) => s.to_string(),
        _ => String::new(),
    }
}

fn read_loop(all: &Objects, object: &OwnedObjectPath) -> Option<Loop> {
    let ifaces = all.get(object)?;
    let image = path_of(bytes(prop(ifaces, "org.freedesktop.UDisks2.Loop", "BackingFile")));
    if image.as_os_str().is_empty() {
        return None;
    }
    let read_only = matches!(prop(ifaces, "org.freedesktop.UDisks2.Block", "ReadOnly"), Some(Value::Bool(true)));
    let mut volumes: Vec<Volume> = volume(object, ifaces, None).into_iter().collect();
    for (part, part_ifaces) in all {
        let table = match prop(part_ifaces, "org.freedesktop.UDisks2.Partition", "Table") {
            Some(Value::ObjectPath(table)) => table.as_str() == object.as_str(),
            _ => false,
        };
        if table {
            let number = match prop(part_ifaces, "org.freedesktop.UDisks2.Partition", "Number") {
                Some(Value::U32(n)) => Some(*n),
                _ => Some(0),
            };
            volumes.extend(volume(part, part_ifaces, number));
        }
    }
    volumes.sort_by_key(|v| v.number);
    Some(Loop {
        image,
        object: object.clone(),
        read_only,
        volumes,
    })
}

/// A mounted filesystem's drive, for its Properties: what it is, where,
/// and what can be done to it.
#[derive(Clone, Debug)]
pub struct DriveInfo {
    block: OwnedObjectPath,
    drive: Option<OwnedObjectPath>,
    pub mount: PathBuf,
    pub fs: String,
    pub label: String,
    pub device: String,
    pub read_only: bool,
    /// A stick, a card, or a disk image: what Eject is for.
    pub removable: bool,
    /// Formattable here: removable, writable, not one udisks calls the system's.
    pub formattable: bool,
    /// The image it is, if it's a disk image.
    pub image: Option<PathBuf>,
    pub what: &'static str,
}

/// What's mounted at `mount`, as udisks knows it.
pub async fn drive(mount: &Path) -> Result<DriveInfo, String> {
    let conn = system().await?;
    let all = objects(&conn).await?;
    let block = "org.freedesktop.UDisks2.Block";
    let (object, ifaces) = all
        .iter()
        .find(|(_, ifaces)| {
            matches!(prop(ifaces, "org.freedesktop.UDisks2.Filesystem", "MountPoints"),
                Some(Value::Array(points)) if points.iter().any(|p| path_of(bytes(Some(p))) == mount))
        })
        .ok_or("udisks doesn't know this drive")?;
    // A disk image: its loop device is this block or the table it's a partition of.
    let table = match prop(ifaces, "org.freedesktop.UDisks2.Partition", "Table") {
        Some(Value::ObjectPath(t)) => Some(OwnedObjectPath::from(t.to_owned())),
        _ => None,
    };
    let image = [Some(object.clone()), table]
        .into_iter()
        .flatten()
        .filter_map(|o| all.get(&o))
        .map(|i| path_of(bytes(prop(i, "org.freedesktop.UDisks2.Loop", "BackingFile"))))
        .find(|p| !p.as_os_str().is_empty());
    let drive = match prop(ifaces, block, "Drive") {
        Some(Value::ObjectPath(d)) if d.as_str() != "/" => Some(OwnedObjectPath::from(d.to_owned())),
        _ => None,
    };
    let flag = |ifaces: &Ifaces, iface: &str, name: &str| matches!(prop(ifaces, iface, name), Some(Value::Bool(true)));
    let removable = image.is_some()
        || drive.as_ref().and_then(|d| all.get(d)).is_some_and(|d| {
            let drive = "org.freedesktop.UDisks2.Drive";
            flag(d, drive, "Removable") || flag(d, drive, "MediaRemovable") || flag(d, drive, "Ejectable")
        });
    let read_only = flag(ifaces, block, "ReadOnly");
    let system = flag(ifaces, block, "HintSystem");
    Ok(DriveInfo {
        block: object.clone(),
        drive,
        mount: mount.to_owned(),
        fs: fs_name(ifaces),
        label: text(prop(ifaces, block, "IdLabel")),
        device: path_of(bytes(prop(ifaces, block, "PreferredDevice"))).display().to_string(),
        read_only,
        removable,
        formattable: removable && !read_only && !system && image.is_none(),
        what: match (&image, removable) {
            (Some(_), _) => "Disk image",
            (None, true) => "Removable drive",
            (None, false) => "Drive",
        },
        image,
    })
}

/// A drive put away: unmounted, then a disk image's loop let go, or a
/// stick ejected (or switched off, if that's what it can do).
pub async fn eject(info: &DriveInfo) -> Result<(), String> {
    if let Some(image) = &info.image {
        let lo = loops().await?.into_iter().find(|l| &l.image == image).ok_or("it's not mounted any more")?;
        return detach(&lo).await;
    }
    let conn = system().await?;
    let fs = proxy(&conn, &info.block, "org.freedesktop.UDisks2.Filesystem").await?;
    let () = fs.call("Unmount", &(HashMap::<&str, Value>::new(),)).await.map_err(failed)?;
    if let Some(drive) = &info.drive {
        let drive = proxy(&conn, drive, "org.freedesktop.UDisks2.Drive").await?;
        // Ejected if it can be, else switched off; either way it's safe to pull.
        let ejected: Result<(), _> = drive.call("Eject", &(HashMap::<&str, Value>::new(),)).await;
        if ejected.is_err() {
            let _: Result<(), _> = drive.call("PowerOff", &(HashMap::<&str, Value>::new(),)).await;
        }
    }
    Ok(())
}

/// Mounts each USB stick or card as it's plugged in (and those already in
/// at start), calling `mounted` with where it went. gvfs did this for
/// COSMIC Files. udisks's HintAuto marks what should be automounted.
pub async fn automount(mut mounted: impl FnMut(PathBuf)) -> Result<(), String> {
    use futures::StreamExt;

    let conn = system().await?;
    let manager = zbus::fdo::ObjectManagerProxy::builder(&conn)
        .destination(UDISKS)
        .map_err(failed)?
        .path("/org/freedesktop/UDisks2")
        .map_err(failed)?
        .build()
        .await
        .map_err(failed)?;
    let mut added = manager.receive_interfaces_added().await.map_err(failed)?;
    let all = objects(&conn).await?;
    for (object, ifaces) in &all {
        if let Some(place) = automount_one(&conn, object, ifaces).await {
            mounted(place);
        }
    }

    while let Some(signal) = added.next().await {
        let Ok(args) = signal.args() else {
            continue;
        };
        if !args.interfaces_and_properties.keys().any(|k| k.as_str() == "org.freedesktop.UDisks2.Filesystem") {
            continue;
        }

        let object = OwnedObjectPath::from(args.object_path.to_owned());
        let all = objects(&conn).await?;
        if let Some(ifaces) = all.get(&object)
            && let Some(place) = automount_one(&conn, &object, ifaces).await
        {
            mounted(place);
        }
    }

    Err("udisks went away".into())
}

/// A notification that a drive was mounted at `place`. True once it's clicked.
/// It waits an hour at most, as cabin-capture's do.
pub async fn announce(place: &Path) -> bool {
    use futures::StreamExt;

    let result: zbus::Result<bool> = async {
        let session = zbus::Connection::session().await?;
        let notifications = zbus::Proxy::new(
            &session,
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
        )
        .await?;
        // Listening before it's up, so no click is missed.
        let mut invoked = notifications.receive_signal("ActionInvoked").await?;
        let mut closed = notifications.receive_signal("NotificationClosed").await?;
        let name = place.file_name().unwrap_or(place.as_os_str()).to_string_lossy();
        let body = format!("Mounted at {}", place.display());
        let hints: HashMap<&str, Value> = HashMap::new();
        let id: u32 = notifications
            .call(
                "Notify",
                &("Files", 0u32, "drive-removable-media", name.as_ref(), body, &["default", "Open"][..], hints, 8000i32),
            )
            .await?;
        let give_up = tokio::time::sleep(Duration::from_secs(3600));
        tokio::pin!(give_up);
        loop {
            tokio::select! {
                Some(signal) = invoked.next() => {
                    if signal.body().deserialize::<(u32, String)>().is_ok_and(|(i, _)| i == id) {
                        return Ok(true);
                    }
                }
                // Expired (1) only moves it from its pop-up to the list, still clickable.
                Some(signal) = closed.next() => {
                    if signal.body().deserialize::<(u32, u32)>().is_ok_and(|(i, reason)| i == id && reason != 1) {
                        return Ok(false);
                    }
                }
                () = &mut give_up => return Ok(false),
            }
        }
    }
    .await;
    result.unwrap_or_else(|err| {
        tracing::warn!("files: no mount notification: {err}");
        false
    })
}

/// Mounted if it's an unmounted filesystem udisks says to automount.
async fn automount_one(conn: &zbus::Connection, object: &OwnedObjectPath, ifaces: &Ifaces) -> Option<PathBuf> {
    let block = "org.freedesktop.UDisks2.Block";
    let flag = |name: &str| matches!(prop(ifaces, block, name), Some(Value::Bool(true)));
    let unmounted = matches!(prop(ifaces, "org.freedesktop.UDisks2.Filesystem", "MountPoints"), Some(Value::Array(p)) if p.is_empty());
    if !unmounted || !flag("HintAuto") || flag("HintIgnore") || flag("HintSystem") {
        return None;
    }

    let fs = proxy(conn, object, "org.freedesktop.UDisks2.Filesystem").await.ok()?;
    match fs.call::<_, _, String>("Mount", &(quietly(),)).await {
        Ok(place) => Some(PathBuf::from(place)),
        Err(err) => {
            tracing::warn!("files: cannot automount {object}: {}", failed(err));
            None
        }
    }
}

/// A drive's filesystem label changed.
pub async fn relabel(info: &DriveInfo, label: &str) -> Result<(), String> {
    let conn = system().await?;
    let fs = proxy(&conn, &info.block, "org.freedesktop.UDisks2.Filesystem").await?;
    fs.call("SetLabel", &(label, HashMap::<&str, Value>::new())).await.map_err(failed)
}

/// The filesystems a drive can be formatted with here (udisks has the tool
/// for each): their udisks name and what people call them.
pub async fn formats() -> Vec<(&'static str, &'static str)> {
    let Ok(conn) = system().await else {
        return Vec::new();
    };
    let Ok(manager) = zbus::Proxy::new(&conn, UDISKS, "/org/freedesktop/UDisks2/Manager", "org.freedesktop.UDisks2.Manager").await
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (kind, name) in [("exfat", "exFAT (any computer)"), ("vfat", "FAT32 (older devices)"), ("ext4", "ext4 (Linux)"), ("ntfs", "NTFS (Windows)")] {
        let can: Result<(bool, String), _> = manager.call("CanFormat", &(kind,)).await;
        if can.is_ok_and(|(available, _)| available) {
            out.push((kind, name));
        }
    }
    out
}

/// A drive erased and given a new filesystem (unmounted first, mounted
/// again after); where it's mounted now. udisks asks for a password
/// itself if the machine's rules want one.
pub async fn format(info: &DriveInfo, kind: &str, label: &str) -> Result<PathBuf, String> {
    let conn = system().await?;
    let fs = proxy(&conn, &info.block, "org.freedesktop.UDisks2.Filesystem").await?;
    let _: Result<(), _> = fs.call("Unmount", &(HashMap::<&str, Value>::new(),)).await;
    let block = proxy(&conn, &info.block, "org.freedesktop.UDisks2.Block").await?;
    let mut options: HashMap<&str, Value> = HashMap::from([
        ("label", Value::from(label)),
        ("update-partition-type", Value::from(true)),
    ]);
    // ext4's top folder the user's, not root's.
    if kind == "ext4" {
        options.insert("take-ownership", Value::from(true));
    }
    let () = block.call("Format", &(kind, options)).await.map_err(failed)?;
    // udisks looks at the new filesystem before it can be mounted.
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let fs = proxy(&conn, &info.block, "org.freedesktop.UDisks2.Filesystem").await?;
        let mounted: Result<String, _> = fs.call("Mount", &(HashMap::<&str, Value>::new(),)).await;
        if let Ok(place) = mounted {
            return Ok(PathBuf::from(place));
        }
    }
    Err("formatted, but it couldn't be mounted again".into())
}

/// A filesystem's name as people know it ("FAT32", "ext4", "ISO 9660").
fn fs_name(ifaces: &Ifaces) -> String {
    let block = "org.freedesktop.UDisks2.Block";
    let kind = text(prop(ifaces, block, "IdType"));
    let version = text(prop(ifaces, block, "IdVersion"));
    match kind.as_str() {
        "vfat" if !version.is_empty() => version,
        "vfat" => "FAT".into(),
        "iso9660" => "ISO 9660".into(),
        "squashfs" => "SquashFS".into(),
        "ntfs" => "NTFS".into(),
        "exfat" => "exFAT".into(),
        _ => kind,
    }
}

/// A block device's filesystem, if it has one udisks can mount.
fn volume(object: &OwnedObjectPath, ifaces: &Ifaces, number: Option<u32>) -> Option<Volume> {
    if !has(ifaces, "org.freedesktop.UDisks2.Filesystem") {
        return None;
    }
    let block = "org.freedesktop.UDisks2.Block";
    let fs = fs_name(ifaces);
    let label = text(prop(ifaces, block, "IdLabel"));
    let name = match text(prop(ifaces, "org.freedesktop.UDisks2.Partition", "Name")) {
        n if !n.is_empty() => n,
        _ => label,
    };
    let size = match prop(ifaces, block, "Size") {
        Some(Value::U64(n)) => *n,
        _ => 0,
    };
    let mounted = match prop(ifaces, "org.freedesktop.UDisks2.Filesystem", "MountPoints") {
        Some(Value::Array(points)) => points.iter().map(|p| path_of(bytes(Some(p)))).collect(),
        _ => Vec::new(),
    };
    Some(Volume {
        object: object.clone(),
        number,
        name,
        fs,
        size,
        mounted,
    })
}

/// Where an AppImage's SquashFS starts: past its ELF part, which ends with
/// its section headers (as the AppImage tools find it). Read from the
/// file, never by running it.
pub fn appimage_offset(path: &Path) -> std::io::Result<u64> {
    let mut file = std::fs::File::open(path)?;
    let mut head = [0u8; 64];
    file.read_exact(&mut head)?;
    let offset = elf_end(&head).ok_or_else(|| std::io::Error::other("not an AppImage (no ELF header)"))?;
    let mut magic = [0u8; 4];
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut magic)?;
    if &magic != b"hsqs" {
        return Err(std::io::Error::other("no SquashFS image in this AppImage"));
    }
    Ok(offset)
}

/// Where an ELF file's last part, its section header table, ends.
fn elf_end(head: &[u8; 64]) -> Option<u64> {
    if &head[..4] != b"\x7fELF" {
        return None;
    }
    let little = head[5] == 1;
    let u16_at = |i: usize| {
        let b = [head[i], head[i + 1]];
        u64::from(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let (shoff, entsize, count) = match head[4] {
        // 32-bit: section headers' offset at 0x20, their size and count at 0x2e and 0x30.
        1 => {
            let b: [u8; 4] = head[0x20..0x24].try_into().ok()?;
            let shoff = u64::from(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) });
            (shoff, u16_at(0x2e), u16_at(0x30))
        }
        // 64-bit: at 0x28, then 0x3a and 0x3c.
        2 => {
            let b: [u8; 8] = head[0x28..0x30].try_into().ok()?;
            let shoff = if little { u64::from_le_bytes(b) } else { u64::from_be_bytes(b) };
            (shoff, u16_at(0x3a), u16_at(0x3c))
        }
        _ => return None,
    };
    shoff.checked_add(entsize.checked_mul(count)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_name() {
        assert_eq!(Kind::of(Path::new("debian.ISO")), Some(Kind::Iso));
        assert_eq!(Kind::of(Path::new("sd.img")), Some(Kind::Disk));
        assert_eq!(Kind::of(Path::new("Krita.AppImage")), Some(Kind::AppImage));
        assert_eq!(Kind::of(Path::new("notes.txt")), None);
        assert!(Kind::Disk.writable() && !Kind::Iso.writable());
        assert!(Kind::Iso.mounts_on_open() && !Kind::AppImage.mounts_on_open());
    }

    #[test]
    fn an_appimage_squashfs_starts_where_its_elf_ends() {
        // A 64-bit ELF header: section headers at 4096, 10 of 64 bytes.
        let mut head = [0u8; 64];
        head[..4].copy_from_slice(b"\x7fELF");
        head[4] = 2;
        head[5] = 1;
        head[0x28..0x30].copy_from_slice(&4096u64.to_le_bytes());
        head[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
        head[0x3c..0x3e].copy_from_slice(&10u16.to_le_bytes());
        assert_eq!(elf_end(&head), Some(4096 + 640));
        let dir = std::env::temp_dir().join(format!("cabin-mount-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = dir.join("x.AppImage");
        let mut bytes = head.to_vec();
        bytes.resize(4736, 0);
        bytes.extend_from_slice(b"hsqs and the rest");
        std::fs::write(&app, &bytes).unwrap();
        assert_eq!(appimage_offset(&app).unwrap(), 4736);
        // Not an ELF, or nothing at its end: refused.
        std::fs::write(&app, b"just text, no elf here at all, padded to sixty-four bytes long....").unwrap();
        assert!(appimage_offset(&app).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Mounts a SquashFS and an ISO through the system's udisks, reads them,
    /// and lets them go: it touches the real machine (/run/media).
    #[test]
    #[ignore = "needs udisks and two images: CABIN_TEST_IMAGES=<dir with test.sqfs and test.iso>"]
    fn images_mount_and_let_go() {
        let dir = PathBuf::from(std::env::var("CABIN_TEST_IMAGES").unwrap());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        for name in ["test.sqfs", "test.iso", "fake.AppImage"] {
            let image = dir.join(name);
            runtime.block_on(async {
                let lo = attach(&image, false).await.unwrap();
                assert!(lo.read_only, "{name}");
                let numbers: Vec<_> = lo.volumes.iter().map(|v| v.number).collect();
                let places = mount(&lo, &numbers).await.unwrap();
                assert_eq!(std::fs::read_to_string(places[0].join("hello.txt")).unwrap(), "hello from the image\n");
                let now = loops().await.unwrap().into_iter().find(|l| l.image == image).unwrap();
                assert_eq!(now.mounts(), places, "{name}");
                detach(&now).await.unwrap();
                tokio::time::sleep(Duration::from_millis(300)).await;
                assert!(loops().await.unwrap().iter().all(|l| l.image != image), "{name}: let go");
            });
        }
        // A disk image with two partitions, writable: both found and named,
        // both mounted, and what's written lands in the image.
        let disk = dir.join("disk.img");
        if disk.exists() {
            runtime.block_on(async {
                let lo = attach(&disk, true).await.unwrap();
                assert!(!lo.read_only);
                let found: Vec<(Option<u32>, &str, &str)> =
                    lo.volumes.iter().map(|v| (v.number, v.name.as_str(), v.fs.as_str())).collect();
                assert_eq!(found, [(Some(1), "EFI", "FAT32"), (Some(2), "root", "ext4")]);
                let places = mount(&lo, &[Some(1), Some(2)]).await.unwrap();
                assert_eq!(places.len(), 2);
                // FAT is mounted as the user's; a fresh ext4's top folder is root's.
                let note = places.iter().find(|p| p.ends_with("EFI")).unwrap().join("written.txt");
                std::fs::write(&note, "kept").unwrap_or_else(|e| panic!("{note:?}: {e}"));
                let now = loops().await.unwrap().into_iter().find(|l| l.image == disk).unwrap();
                detach(&now).await.unwrap();
                // Back in: what was written is there.
                let again = attach(&disk, false).await.unwrap();
                let places = mount(&again, &[Some(1)]).await.unwrap();
                assert_eq!(std::fs::read_to_string(places[0].join("written.txt")).unwrap(), "kept");
                let now = loops().await.unwrap().into_iter().find(|l| l.image == disk).unwrap();
                detach(&now).await.unwrap();
            });
        }
    }
}
