// SPDX-License-Identifier: GPL-3.0-only

//! Cabin's file explorer, laid out like the Files of GNOME and the
//! Explorer of Windows: tabs along the top, back and forward and a path
//! you can click or type, the places down the left, the folder as a list
//! or a grid of thumbnails, a status line at the foot. In the panels'
//! slate glass (frosted, so nothing behind reads), Tabler for its own icons
//! and the vscode-icons pack for files.
//!
//! One process draws every window (`cabin-files`, started by the session
//! bus and kept running, so a window opens at once): explorer windows,
//! and the Open and Save dialogs apps ask the portal for (`portal`).
//! Folders are read off the UI thread; only the rows in view are built, so
//! a folder of fifty thousand files scrolls as one of fifty.

pub mod archive;
pub mod file_icons;
pub mod fs;
pub mod mime;
pub mod mount;
pub mod ops;
pub mod portal;
pub mod props;
pub mod thumbs;
mod view;

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use cosmic::{
    Application as _, Element, Task, app,
    iced::{
        self, Point, Size, Subscription,
        clipboard::dnd::DndAction,
        event,
        keyboard::{Key, Modifiers, key::Named},
        mouse, window,
    },
    widget,
};

use crate::backend::apps::App;
use fs::{Entry, Prefs, Sort};
use ops::{Op, Undo};

pub const APP_ID: &str = "dev.troy.Cabin.Files";

// The layout's fixed sizes, which the rows in view are worked out from.
pub const TITLE_H: f32 = 44.0;
pub const TOOL_H: f32 = 50.0;
pub const STATUS_H: f32 = 32.0;
pub const SIDEBAR_W: f32 = 216.0;
pub const HEADER_H: f32 = 30.0;
/// How long a listing runs before the tab says it's loading.
pub const LOADING_SHOWN: Duration = Duration::from_millis(300);
pub const ROW_H: f32 = 32.0;
pub const CELL_W: f32 = 112.0;
pub const CELL_H: f32 = 132.0;
pub const PAD: f32 = 8.0;
/// Rows built past each edge of the view, so a fast scroll finds them.
const OVERSCAN: usize = 6;

/// What a tab shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Loc {
    Dir(PathBuf),
    Trash,
    /// A folder inside an archive (the archive, the path inside: empty for
    /// its top), read without unpacking it.
    Archive(PathBuf, PathBuf),
}

impl Loc {
    pub fn dir(&self) -> Option<&Path> {
        match self {
            Loc::Dir(path) => Some(path),
            Loc::Trash | Loc::Archive(..) => None,
        }
    }

    pub fn title(&self) -> String {
        match self {
            Loc::Trash => "Trash".into(),
            Loc::Dir(path) if *path == fs::home() => "Home".into(),
            Loc::Dir(path) if path == Path::new("/") => "Computer".into(),
            Loc::Dir(path) => ops::name(path),
            Loc::Archive(archive, inner) if inner.as_os_str().is_empty() => ops::name(archive),
            Loc::Archive(_, inner) => ops::name(inner),
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Loc::Trash => "trash",
            Loc::Dir(path) if *path == fs::home() => "home",
            Loc::Dir(_) => "folder",
            Loc::Archive(..) => "file-zip",
        }
    }

    /// Where an entry listed here leads when opened: a folder, an archive
    /// (browsed like one), or a folder inside the archive shown.
    pub fn entered(&self, entry: &Entry) -> Option<Loc> {
        match self {
            Loc::Archive(archive, _) if entry.dir => {
                Some(Loc::Archive(archive.clone(), archive::member(archive, &entry.path)))
            }
            Loc::Archive(..) => None,
            _ if entry.dir => Some(Loc::Dir(entry.path.clone())),
            _ if archive::Format::of(&entry.path).is_some() => Some(Loc::Archive(entry.path.clone(), PathBuf::new())),
            _ => None,
        }
    }
}

/// A search under the tab's folder: what the folder itself holds at once,
/// fd's finds from below as they come.
pub struct Search {
    pub query: String,
    pub found: Vec<Entry>,
    pub running: bool,
    stop: Arc<AtomicBool>,
    generation: u64,
}

pub struct Tab {
    pub id: u64,
    pub loc: Loc,
    back: Vec<Loc>,
    forward: Vec<Loc>,
    pub entries: Vec<Entry>,
    /// What's listed, in order: places in `items()`.
    pub shown: Vec<usize>,
    pub selected: HashSet<PathBuf>,
    anchor: Option<PathBuf>,
    /// The keyboard's place.
    pub focus: Option<PathBuf>,
    /// A press on a selected item: the rest unselect on release, unless
    /// it turned into a drag.
    pending_single: Option<PathBuf>,
    pub loading: bool,
    /// When the listing under way began: it's said to be loading once it's
    /// taken `LOADING_SHOWN` (sooner, a quick one would only flash it).
    pub loading_since: Instant,
    /// The archive's bytes the listing under way has read (a compressed
    /// tar, read through), against its size for how far along it is.
    pub read: Arc<AtomicU64>,
    pub error: Option<String>,
    generation: u64,
    listing: Listing,
    pub scroll: f32,
    pub path_edit: Option<String>,
    pub search: Option<Search>,
    pub rename: Option<(PathBuf, String)>,
    select_after: Vec<PathBuf>,
    rename_after: Option<PathBuf>,
    /// Free and total bytes where it is.
    pub room: Option<(u64, u64)>,
    /// Things can be made, changed and removed here (see `fs::writable`):
    /// else what would is neither offered nor done.
    pub writable: bool,
}

/// The one archive picked in a folder, if that's what's picked.
fn one_archive(win: &Win) -> Option<PathBuf> {
    match win.tab().selection().as_slice() {
        [one] if !one.dir && archive::Format::of(&one.path).is_some() => Some(one.path.clone()),
        _ => None,
    }
}

/// The one disk image picked in a folder, if that's what's picked.
fn one_image(win: &Win) -> Option<PathBuf> {
    match win.tab().selection().as_slice() {
        [one] if !one.dir && mount::Kind::of(&one.path).is_some() => Some(one.path.clone()),
        _ => None,
    }
}

/// An extraction with its answer to names already there.
fn with_taken(mut op: Op, answer: archive::Taken) -> Op {
    if let Op::Unpack { taken, .. } = &mut op {
        *taken = answer;
    }
    op
}

/// A tab's listing under way, given up once this goes: the tab moved on
/// (a new one replaces it) or closed.
struct Listing(Arc<AtomicBool>);

impl Drop for Listing {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

impl Tab {
    fn new(id: u64, loc: Loc) -> Self {
        Tab {
            id,
            loc,
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            shown: Vec::new(),
            selected: HashSet::new(),
            anchor: None,
            focus: None,
            pending_single: None,
            loading: true,
            loading_since: Instant::now(),
            read: Arc::default(),
            error: None,
            generation: 0,
            listing: Listing(Arc::new(AtomicBool::new(false))),
            scroll: 0.0,
            path_edit: None,
            search: None,
            rename: None,
            select_after: Vec::new(),
            rename_after: None,
            room: None,
            writable: true,
        }
    }

    pub fn items(&self) -> &[Entry] {
        match &self.search {
            Some(search) => &search.found,
            None => &self.entries,
        }
    }

    pub fn entry(&self, i: usize) -> Option<&Entry> {
        self.items().get(*self.shown.get(i)?)
    }

    fn index_of(&self, path: &Path) -> Option<usize> {
        (0..self.shown.len()).find(|&i| self.entry(i).is_some_and(|e| e.path == path))
    }

    /// The selected items in the order they're listed.
    pub fn selection(&self) -> Vec<&Entry> {
        (0..self.shown.len())
            .filter_map(|i| self.entry(i))
            .filter(|e| self.selected.contains(&e.path))
            .collect()
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.selection().into_iter().map(|e| e.path.clone()).collect()
    }

    pub fn in_trash(&self) -> bool {
        self.loc == Loc::Trash
    }

    /// Inside an archive: read only, nothing dragged out or dropped in.
    pub fn in_archive(&self) -> bool {
        matches!(self.loc, Loc::Archive(..))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuKind {
    /// On the selection.
    Items,
    /// On the folder's empty room.
    Background,
    /// On a place in the sidebar; whether it's a bookmark.
    Place(PathBuf, bool),
    Tab(usize),
    /// On the Trash in the sidebar.
    Trash,
    /// The toolbar's ⋯.
    More,
    /// The dialog's file types.
    Filter,
}

#[derive(Clone, Debug)]
pub struct Menu {
    pub at: Point,
    pub kind: MenuKind,
    /// The row whose submenu shows, by its place in the menu.
    pub sub: Option<usize>,
}

pub enum Dialog {
    Delete(Vec<PathBuf>),
    EmptyTrash,
    OpenWith(OpenForm),
    /// A save over files already there.
    Overwrite(Vec<PathBuf>),
    Errors(Vec<String>),
    /// How to pack the selection: the Compress dialog.
    Compress(CompressForm),
    /// Where and how to unpack an archive: the Extract dialog.
    Extract(ExtractForm),
    /// Names an extraction would land on, to choose what becomes of them.
    Clash { op: Op, paths: Vec<PathBuf> },
    /// How to mount a disk image: the Mount dialog.
    Mount(MountForm),
    /// An executable file opened: run it, or show what's in it?
    Run(PathBuf),
}

/// The answer to running an executable file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RunHow {
    Run,
    /// In a terminal that stays open after it, to read what it said.
    Terminal,
    /// Opened as a file (in its app), or an AppImage mounted, not run.
    Show,
}

/// The Mount dialog's choices, over a read-only look into the image.
pub struct MountForm {
    pub image: PathBuf,
    pub kind: mount::Kind,
    pub size: u64,
    /// The image set up read-only to see what's in it; none while looking.
    pub probe: Option<Result<mount::Loop, String>>,
    /// Which of the probe's volumes to mount.
    pub checked: Vec<bool>,
    pub writable: bool,
    pub open: bool,
    pub keep: bool,
}

impl MountForm {
    pub fn ready(&self) -> bool {
        matches!(self.probe, Some(Ok(_))) && self.checked.iter().any(|&on| on)
    }

    fn edit(&mut self, edit: MountEdit) {
        match edit {
            MountEdit::Volume(i, on) => {
                if let Some(checked) = self.checked.get_mut(i) {
                    *checked = on;
                }
            }
            MountEdit::Writable(on) => self.writable = on && self.kind.writable(),
            MountEdit::Open(on) => self.open = on,
            MountEdit::Keep(on) => self.keep = on,
        }
    }

    /// The probe, which a closed dialog lets go of (if it didn't mount it).
    fn release(self) -> T {
        match self.probe {
            Some(Ok(lo)) => Task::future(async move {
                let _ = mount::detach(&lo).await;
                Message::Nothing
            })
            .map(msg),
            _ => none(),
        }
    }
}

/// A change in the Mount dialog.
#[derive(Clone, Debug)]
pub enum MountEdit {
    /// A volume, by its place in the probe's list, checked or not.
    Volume(usize, bool),
    Writable(bool),
    Open(bool),
    Keep(bool),
}

/// The Compress dialog's choices.
pub struct CompressForm {
    pub items: Vec<PathBuf>,
    names: Vec<String>,
    /// One file: it may be compressed alone, not wrapped in a tar.
    pub one_file: bool,
    pub wrap: bool,
    pub name: String,
    /// The name as last offered: a format change renames it until typed over.
    offered: String,
    pub format: archive::Format,
    pub level: u32,
    pub password: String,
    pub save_in: PathBuf,
    /// The file it would make is there already.
    pub taken: bool,
    /// (files, bytes) to pack, once counted; none inside if they couldn't be.
    pub counted: Option<Option<(u64, u64)>>,
}

impl CompressForm {
    fn new(items: Vec<PathBuf>, names: Vec<String>, one_file: bool, save_in: PathBuf) -> Self {
        let format = if one_file {
            archive::Format::Single(archive::Squeeze::Zst)
        } else {
            archive::Format::Tar(archive::Squeeze::Zst)
        };
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let name = format.offered_name(&refs, one_file);
        let mut form = CompressForm {
            items,
            names,
            one_file,
            wrap: !one_file,
            offered: name.clone(),
            name,
            format,
            level: format.levels().map_or(0, |(_, _, default)| default),
            password: String::new(),
            save_in,
            taken: false,
            counted: None,
        };
        form.check();
        form
    }

    /// The formats its menu offers now.
    pub fn choices(&self) -> Vec<archive::Format> {
        archive::Format::choices(self.wrap || !self.one_file)
    }

    pub fn file_name(&self) -> String {
        format!("{}.{}", self.name.trim(), self.format.extension())
    }

    /// A name that makes a file here: something, and no folder in it.
    pub fn ready(&self) -> bool {
        let name = self.name.trim();
        !name.is_empty() && !name.contains('/') && name != "." && name != ".."
    }

    fn check(&mut self) {
        self.taken = self.ready() && std::fs::symlink_metadata(self.save_in.join(self.file_name())).is_ok();
    }

    fn set_format(&mut self, format: archive::Format) {
        let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        if self.name == self.offered {
            self.offered = format.offered_name(&names, self.one_file);
            self.name = self.offered.clone();
        }
        // Each format counts its own levels: back to its default.
        self.level = format.levels().map_or(0, |(_, _, default)| default);
        self.format = format;
    }

    fn edit(&mut self, edit: CompressEdit) {
        use archive::{Format, Squeeze};
        match edit {
            CompressEdit::Name(name) => self.name = name,
            CompressEdit::Format(i) => {
                if let Some(&format) = self.choices().get(i) {
                    self.set_format(format);
                }
            }
            CompressEdit::Wrap(wrap) => {
                self.wrap = wrap;
                let format = match (self.format, wrap) {
                    (Format::Single(squeeze), true) => Format::Tar(squeeze),
                    (Format::Tar(Squeeze::None), false) => Format::Single(Squeeze::Zst),
                    (Format::Tar(squeeze), false) => Format::Single(squeeze),
                    (format, _) => format,
                };
                self.set_format(format);
            }
            CompressEdit::Level(level) => self.level = level,
            CompressEdit::Password(password) => self.password = password,
            CompressEdit::KeepBoth => {
                let free = ops::free_name(&self.save_in.join(self.file_name()), false);
                let suffix = format!(".{}", self.format.extension());
                if let Some(name) = ops::name(&free).strip_suffix(&suffix) {
                    self.name = name.to_owned();
                }
            }
        }
        self.check();
    }

    fn op(self) -> Op {
        let password = (self.format.encrypts() && !self.password.is_empty()).then(|| archive::Secret(self.password.clone()));
        Op::Compress {
            to: self.save_in.join(self.file_name()),
            format: self.format,
            options: archive::Options {
                level: self.format.levels().map(|_| self.level),
                password,
            },
            replace: self.taken,
            items: self.items,
        }
    }
}

/// A change in the Compress dialog.
#[derive(Clone, Debug)]
pub enum CompressEdit {
    Name(String),
    /// By its place in `CompressForm::choices`.
    Format(usize),
    Wrap(bool),
    Level(u32),
    Password(String),
    /// The name taken: the next free one instead.
    KeepBoth,
}

/// What the Extract dialog's "If a file already exists" offers.
pub const TAKEN: [(&str, Option<archive::Taken>); 4] = [
    ("Ask each time", None),
    ("Keep both", Some(archive::Taken::KeepBoth)),
    ("Replace", Some(archive::Taken::Replace)),
    ("Skip", Some(archive::Taken::Skip)),
];

/// The Open With dialog: an app picked from those for the type or any
/// other, or a command typed; made the type's default if asked.
pub struct OpenForm {
    pub files: Vec<PathBuf>,
    /// Their type, when they share one: what "always" is for.
    pub mime: Option<&'static str>,
    /// The apps that say they open it, the default first; then the rest.
    pub suggested: Vec<App>,
    pub others: Vec<App>,
    pub query: String,
    /// The app picked (its id); its command and terminal, as picked or
    /// as edited since.
    pub picked: Option<String>,
    pub command: String,
    pub terminal: bool,
    pub always: bool,
}

#[derive(Clone, Debug)]
pub enum OpenEdit {
    Query(String),
    Pick(String),
    Command(String),
    Terminal(bool),
    Always(bool),
}

impl OpenForm {
    pub(super) fn new(files: Vec<PathBuf>) -> Self {
        let types: Vec<&'static str> = files.iter().map(|f| mime::detect(f)).collect();
        let mime = types.first().copied().filter(|m| types.iter().all(|t| t == m) && *m != mime::UNKNOWN);
        let suggested = types.first().map(|m| mime::apps_for(m)).unwrap_or_default();
        let others = mime::all_openers().into_iter().filter(|a| !suggested.iter().any(|s| s.id == a.id)).collect();
        let mut form = OpenForm {
            files,
            mime,
            suggested,
            others,
            query: String::new(),
            picked: None,
            command: String::new(),
            terminal: false,
            always: false,
        };
        if let Some(first) = form.suggested.first().map(|a| a.id.clone()) {
            form.edit(OpenEdit::Pick(first));
        }
        form
    }

    fn app(&self) -> Option<&App> {
        let id = self.picked.as_ref()?;
        self.suggested.iter().chain(&self.others).find(|a| a.id == *id)
    }

    /// The app picked, its command untouched: started as itself.
    pub(super) fn as_is(&self) -> Option<&App> {
        self.app().filter(|a| a.command() == self.command.trim() && a.terminal() == self.terminal)
    }

    pub fn ready(&self) -> bool {
        !self.command.trim().is_empty()
    }

    /// What's picked made the type's default for every app (xdg-open
    /// runs desktop entries): the app, or the command kept as an app of
    /// its own. Its name, to say so.
    pub(super) fn make_default(&self) -> std::io::Result<String> {
        let mime = self.mime.ok_or_else(|| std::io::Error::other("these aren't all of one kind"))?;
        let (file, name) = match self.as_is() {
            Some(app) => (app.file.clone(), app.name.clone()),
            None => (
                mime::save_command(&self.command, self.terminal, mime)?,
                self.command.split_whitespace().next().unwrap_or_default().to_owned(),
            ),
        };
        mime::set_default(mime, &file)?;
        Ok(name)
    }

    pub(super) fn edit(&mut self, edit: OpenEdit) {
        match edit {
            OpenEdit::Query(query) => self.query = query,
            OpenEdit::Pick(id) => {
                if let Some((command, terminal)) =
                    self.suggested.iter().chain(&self.others).find(|a| a.id == id).map(|a| (a.command().to_owned(), a.terminal()))
                {
                    self.command = command;
                    self.terminal = terminal;
                    self.picked = Some(id);
                }
            }
            OpenEdit::Command(command) => self.command = command,
            OpenEdit::Terminal(on) => self.terminal = on,
            OpenEdit::Always(on) => self.always = on,
        }
    }
}

/// The Extract dialog's choices.
pub struct ExtractForm {
    pub archive: PathBuf,
    pub to: PathBuf,
    pub in_folder: bool,
    pub folder: String,
    /// None: asked first, once what's there is known.
    pub taken: Option<archive::Taken>,
    pub show: bool,
    pub trash: bool,
    /// (files, bytes) it holds, once counted; none inside if it couldn't be.
    pub counted: Option<Option<(u64, u64)>>,
    /// The counting (a compressed tar is read through), given up with the dialog.
    counting: Listing,
}

impl ExtractForm {
    fn new(archive: PathBuf) -> Self {
        ExtractForm {
            to: archive.parent().filter(|p| fs::writable(p)).map(Path::to_owned).unwrap_or_else(fs::home),
            folder: archive::stem(&archive),
            archive,
            in_folder: true,
            taken: None,
            show: true,
            trash: false,
            counted: None,
            counting: Listing(Arc::new(AtomicBool::new(false))),
        }
    }

    pub fn ready(&self) -> bool {
        let name = self.folder.trim();
        !self.in_folder || (!name.is_empty() && !name.contains('/') && name != "." && name != "..")
    }

    fn edit(&mut self, edit: ExtractEdit) {
        match edit {
            ExtractEdit::InFolder(on) => self.in_folder = on,
            ExtractEdit::Folder(name) => self.folder = name,
            ExtractEdit::Taken(i) => self.taken = TAKEN.get(i).and_then(|(_, taken)| *taken),
            ExtractEdit::Show(on) => self.show = on,
            ExtractEdit::Trash(on) => self.trash = on,
        }
    }

    fn op(&self) -> Op {
        Op::Unpack {
            archive: self.archive.clone(),
            to: self.to.clone(),
            folder: self.in_folder.then(|| self.folder.trim().to_owned()),
            taken: self.taken.unwrap_or(archive::Taken::KeepBoth),
            show: self.show,
            trash: self.trash,
        }
    }
}

/// A change in the Extract dialog.
#[derive(Clone, Debug)]
pub enum ExtractEdit {
    InFolder(bool),
    Folder(String),
    /// By its place in `TAKEN`.
    Taken(usize),
    Show(bool),
    Trash(bool),
}

/// A window that is an Open or Save dialog.
pub struct Chooser {
    pub choice: portal::Choice,
    /// The name typed (Save).
    pub name: String,
    pub filter: Option<usize>,
}

pub struct Win {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub size: Size,
    /// Maximized or fullscreen: the caption shows "restore".
    pub maximized: bool,
    /// Square corners: maximized, or tiled (the compositor rounds a tile).
    pub square: bool,
    pub focused: bool,
    /// The pointer, in the window.
    pub cursor: Point,
    pub menu: Option<Menu>,
    pub dialog: Option<Dialog>,
    pub chooser: Option<Chooser>,
    pub scroll_id: widget::Id,
    pub search_id: widget::Id,
    pub path_id: widget::Id,
    pub rename_id: widget::Id,
    pub name_id: widget::Id,
    /// A dialog's field that takes the keys when it opens.
    pub field_id: widget::Id,
    /// A rubber band: where it started and is now (content), and what was
    /// selected before it (kept with Ctrl).
    pub band: Option<(Point, Point, HashSet<PathBuf>)>,
    /// A folder under a drag.
    pub drop_on: Option<PathBuf>,
    /// The sidebar's width when there's room for it (the one dragged, for all windows).
    pub side: f32,
    /// An edge being dragged: which, where the pointer started, the width then.
    pub resizing: Option<(Edge, f32, f32)>,
    /// The tab a drag is over, lit.
    pub drag_tab: Option<usize>,
    /// The folder or tab a drag is held over: opened after a moment.
    pub spring: crate::ui::spring::Spring<Spot>,
    /// Something from here is being dragged (Escape calls it off).
    pub dragging: bool,
}

/// An edge that's dragged to resize what's beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    /// The sidebar's right edge.
    Sidebar,
    /// A list column's left edge (the name takes what's left).
    Size,
    Date,
    Kind,
}

impl Win {
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    /// No drag from here any more: nothing lit for it, nothing waiting to open.
    fn end_drag(&mut self) {
        self.dragging = false;
        self.drop_on = None;
        self.drag_tab = None;
        self.spring.over(None);
    }

    /// The sidebar's width: none in a narrow window, as GNOME's Files folds it.
    pub fn sidebar(&self) -> f32 {
        if self.size.width < 700.0 { 0.0 } else { self.side }
    }

    /// The folder's width.
    pub fn list_width(&self) -> f32 {
        self.size.width - self.sidebar() - PAD
    }

    /// How many cells a grid row holds. From the window's size, kept on
    /// every resize (a scroll's viewport isn't: it went stale on maximize).
    pub fn columns(&self) -> usize {
        (((self.list_width() - 3.0 * PAD) / CELL_W).floor() as usize).max(1)
    }

    pub fn view_height(&self) -> f32 {
        (self.size.height - TITLE_H - TOOL_H - STATUS_H - HEADER_H).max(ROW_H)
    }
}

/// Files on the clipboard and in a drag: GNOME's list (with copy or cut),
/// a URI list, and paths as text.
/// What a drag held still opens: a folder, a tab (by place).
#[derive(Clone, Debug, PartialEq)]
pub enum Spot {
    Dir(PathBuf),
    Tab(usize),
}

#[derive(Clone, Debug, Default)]
pub struct FileList {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

const GNOME_FILES: &str = "x-special/gnome-copied-files";
const URI_LIST: &str = "text/uri-list";

impl cosmic::iced::clipboard::mime::AsMimeTypes for FileList {
    fn available(&self) -> Cow<'static, [String]> {
        Cow::Owned(vec![
            GNOME_FILES.to_owned(),
            URI_LIST.to_owned(),
            "text/plain;charset=utf-8".to_owned(),
            "text/plain".to_owned(),
        ])
    }

    fn as_bytes(&self, mime: &str) -> Option<Cow<'static, [u8]>> {
        let uris = || self.paths.iter().map(|p| fs::file_uri(p));
        let text = match mime {
            GNOME_FILES => std::iter::once(if self.cut { "cut" } else { "copy" }.to_owned())
                .chain(uris())
                .collect::<Vec<_>>()
                .join("\n"),
            URI_LIST => uris().map(|u| u + "\r\n").collect(),
            _ => self
                .paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        Some(Cow::Owned(text.into_bytes()))
    }
}

impl cosmic::iced::clipboard::mime::AllowedMimeTypes for FileList {
    fn allowed() -> Cow<'static, [String]> {
        Cow::Owned(vec![GNOME_FILES.to_owned(), URI_LIST.to_owned()])
    }
}

impl TryFrom<(Vec<u8>, String)> for FileList {
    type Error = ();

    fn try_from((data, mime): (Vec<u8>, String)) -> Result<Self, ()> {
        let text = String::from_utf8_lossy(&data);
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
        let cut = if mime == GNOME_FILES {
            lines.next() == Some("cut")
        } else {
            false
        };
        let paths: Vec<PathBuf> = lines.filter_map(fs::uri_path).collect();
        if paths.is_empty() {
            Err(())
        } else {
            Ok(FileList { paths, cut })
        }
    }
}

/// What the menus and keys do.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Open,
    OpenWith,
    /// Opened with this app (its id), from the Open With submenu.
    OpenWithApp(String),
    /// The path of where the tab is, copied (the path bar's button).
    CopyLocation,
    OpenInTab,
    OpenInWindow,
    Cut,
    Copy,
    Paste,
    CopyPath,
    Rename,
    Trash,
    Delete,
    Restore,
    EmptyTrash,
    NewFolder,
    SelectAll,
    Terminal,
    ToggleHidden,
    Grid(bool),
    Sort(Sort),
    Bookmark(PathBuf, bool),
    Undo,
    ShowLocation,
    NewWindow,
    Reload,
    PlaceInTab(PathBuf),
    CloseTab(usize),
    CloseOthers(usize),
    /// The selection packed into an archive of this kind, beside it.
    CompressAs(archive::Format),
    /// The members picked (or all shown) out of the archive, beside it.
    Extract,
    /// The archive picked, all it holds, into a new folder beside it.
    ExtractNew,
    /// The archive picked, all it holds, loose beside it.
    ExtractHere,
    /// The Extract dialog for the archive picked.
    ExtractOther,
    /// The Compress dialog for the selection.
    CompressOther,
    /// The disk image picked mounted (writable if true): what's in it, all of it.
    Mount(bool),
    /// The Mount dialog for the disk image picked.
    MountOther,
    /// The mounted image picked: its folder.
    OpenMount,
    /// Properties of what's picked (or of the folder, picking nothing).
    Properties,
    /// Properties of the drive mounted there.
    DriveProps(PathBuf),
    Unmount,
}

#[derive(Clone, Debug)]
pub enum OpEvent {
    Progress(ops::Progress),
    Done(Arc<ops::Outcome>),
}

#[derive(Clone, Debug)]
pub enum Message {
    Nothing,
    Font,
    Bus(portal::Request),
    Closed(window::Id),
    Resized(window::Id, Size),
    /// (maximized or fullscreen, square-cornered: that or tiled)
    Maximized(window::Id, bool, bool),
    Focus(window::Id, bool),
    Cursor(window::Id, Point),
    Modifiers(Modifiers),
    Key(window::Id, Key, Modifiers, bool),
    Released(window::Id),
    Drag(window::Id),
    ToggleMaximize(window::Id),
    Minimize(window::Id),
    Close(window::Id),
    NewTab(window::Id, Option<PathBuf>),
    PickTab(window::Id, usize),
    Go(window::Id, Loc),
    Back(window::Id),
    Forward(window::Id),
    Up(window::Id),
    Listed(window::Id, u64, u64, Arc<Result<Vec<Entry>, String>>),
    Changed(PathBuf),
    Reload(PathBuf),
    EditPath(window::Id),
    PathInput(window::Id, String),
    PathGo(window::Id),
    SearchInput(window::Id, String),
    RunSearch(window::Id, u64, u64),
    Found(window::Id, u64, u64, Option<Arc<Vec<Entry>>>),
    SearchSubmit(window::Id),
    Press(window::Id, usize),
    Activate(window::Id, usize),
    RightPress(window::Id, Option<usize>),
    MiddlePress(window::Id, usize),
    BandStart(window::Id),
    Scrolled(window::Id, f32),
    DragStarted(window::Id),
    /// A drag from here dropped somewhere, or called off.
    DragEnded(window::Id),
    DragOver(window::Id, Option<PathBuf>),
    /// A drag over a tab (or off it).
    DragOverTab(window::Id, Option<usize>),
    /// A frame while a drag waits on a folder or tab: drawn brighter, and
    /// opened once it's waited long enough.
    Frame,
    Dropped(window::Id, PathBuf, Option<FileList>, DndAction),
    Menu(window::Id, MenuKind),
    CloseMenu(window::Id),
    Do(window::Id, Act),
    RenameInput(window::Id, String),
    RenameDone(window::Id),
    DialogClose(window::Id),
    DialogConfirm(window::Id),
    /// The Open With dialog edited; an app in it double-clicked (its id).
    OpenForm(window::Id, OpenEdit),
    OpenWithNow(window::Id, String),
    /// A menu row's submenu shown, or none.
    MenuSub(window::Id, Option<usize>),
    Op(u64, OpEvent),
    StopJob(u64),
    Thumb(PathBuf, Option<Arc<thumbs::Picture>>),
    /// An archive's files and their size unpacked, measured.
    Measured(PathBuf, Option<(u64, u64)>),
    CompressForm(window::Id, CompressEdit),
    ExtractForm(window::Id, ExtractEdit),
    /// The open dialog's folder to be chosen (its Change…), and the one chosen.
    ChooseFolder(window::Id),
    FolderChosen(window::Id, PathBuf),
    /// What a dialog is about (its first item, or its archive), counted.
    Counted(window::Id, PathBuf, Option<(u64, u64)>),
    /// What an extraction would land on, found: asked about, or it starts.
    Clashes(window::Id, Op, Vec<PathBuf>),
    ClashAnswer(window::Id, archive::Taken),
    /// The images mounted now, read from udisks.
    Images(Vec<mount::Loop>),
    /// An image mounted (where), or why not; its folder shown if `open`,
    /// unmounted with the explorer unless kept.
    Mounted { win: window::Id, image: PathBuf, result: Result<Vec<PathBuf>, String>, open: bool, keep: bool },
    /// An image unmounted from these places, or why not.
    Unmounted(window::Id, PathBuf, Vec<PathBuf>, Result<(), String>),
    /// A mounted image ejected (from its drive in the sidebar).
    Eject(window::Id, PathBuf),
    /// A drive mounted there ejected (from the sidebar).
    EjectDrive(window::Id, PathBuf),
    /// Something in a Properties window.
    Props(window::Id, props::PropsMsg),
    /// An edge pressed to be dragged.
    ResizeStart(window::Id, Edge),
    /// The answer to the Run dialog.
    Run(window::Id, RunHow),
    /// The Mount dialog's look into its image.
    Probed(window::Id, PathBuf, Result<mount::Loop, String>),
    MountForm(window::Id, MountEdit),
    Paste(window::Id, Option<FileList>),
    NameInput(window::Id, String),
    Accept(window::Id),
    PickFilter(window::Id, usize),
    RefreshPlaces,
    Places(Arc<(Vec<fs::Place>, Vec<(fs::Place, Option<(u64, u64)>)>, bool)>),
    NoticeGone(u64),
}

pub struct Job {
    pub id: u64,
    pub op: Op,
    pub progress: ops::Progress,
    stop: Arc<AtomicBool>,
    win: window::Id,
}

/// What the program starts with: windows on these folders, or (started by
/// the bus) none until asked.
#[derive(Clone, Debug, Default)]
pub struct Start {
    pub open: Option<Vec<PathBuf>>,
}

pub struct Files {
    core: app::Core,
    pub windows: BTreeMap<window::Id, Win>,
    pub prefs: Prefs,
    pub modifiers: Modifiers,
    pub thumbs: HashMap<PathBuf, widget::image::Handle>,
    asked: HashSet<PathBuf>,
    /// Archives' sizes unpacked, by path: none while being measured.
    // shortcut: kept by path alone, so an archive rewritten in place shows
    // its old size until a restart; key it by the file's time if that shows.
    pub unpacked: HashMap<PathBuf, Option<(u64, u64)>>,
    /// Disk images mounted now (by udisks, whoever asked), by image.
    pub images: HashMap<PathBuf, mount::Loop>,
    /// Images this mounted not to be kept: unmounted when its last window closes.
    passing: HashSet<PathBuf>,
    /// Properties windows, each of its own.
    pub props: BTreeMap<window::Id, props::Props>,
    pub jobs: Vec<Job>,
    pub undo: Option<Undo>,
    /// A line in the status bar for a while, with Undo when there is one.
    pub notice: Option<(String, u64)>,
    pub places: Vec<fs::Place>,
    pub bookmarks: Vec<fs::Place>,
    pub drives: Vec<(fs::Place, Option<(u64, u64)>)>,
    pub trash_full: bool,
    next: u64,
    reloads: HashSet<PathBuf>,
}

type T = Task<cosmic::Action<Message>>;

fn msg(m: Message) -> cosmic::Action<Message> {
    cosmic::action::app(m)
}

fn none() -> T {
    Task::none()
}

// ---- watching folders

type Changes = futures::channel::mpsc::UnboundedReceiver<PathBuf>;

/// The watcher, made on first use (the first window may ask before the
/// subscription runs), and its news until the subscription takes it.
struct Watching {
    watcher: Option<notify::RecommendedWatcher>,
    watched: HashSet<PathBuf>,
    news: Option<Changes>,
}

static WATCHING: Mutex<Option<Watching>> = Mutex::new(None);

fn watching<R>(f: impl FnOnce(&mut Watching) -> R) -> Option<R> {
    let mut slot = WATCHING.lock().ok()?;
    let watching = slot.get_or_insert_with(|| {
        let (tx, rx) = futures::channel::mpsc::unbounded::<PathBuf>();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else { return };
            if matches!(event.kind, notify::EventKind::Access(_)) {
                return;
            }
            for path in event.paths {
                if let Some(parent) = path.parent() {
                    let _ = tx.unbounded_send(parent.to_owned());
                }
                let _ = tx.unbounded_send(path);
            }
        })
        .map_err(|err| tracing::warn!("files: cannot watch folders: {err}"))
        .ok();
        Watching {
            watcher,
            watched: HashSet::new(),
            news: Some(rx),
        }
    });
    Some(f(watching))
}

/// USB sticks mounted as they're plugged in, the sidebar read again after each.
fn automount() -> Subscription<Message> {
    Subscription::run(|| {
        iced::stream::channel(8, |output: futures::channel::mpsc::Sender<Message>| async move {
            let result = mount::automount(|place| {
                let _ = output.clone().try_send(Message::RefreshPlaces);
                let mut output = output.clone();
                tokio::spawn(async move {
                    if mount::announce(&place).await {
                        let _ = futures::SinkExt::send(&mut output, Message::Bus(portal::Request::Open(vec![place]))).await;
                    }
                });
            })
            .await;
            if let Err(err) = result {
                tracing::warn!("files: no automounting: {err}");
            }

            futures::future::pending().await
        })
    })
}

/// Changes in the folders shown, as the folders they're in.
fn watch() -> Subscription<Message> {
    Subscription::run(|| {
        iced::stream::channel(64, |mut output: futures::channel::mpsc::Sender<Message>| async move {
            use futures::{SinkExt, StreamExt};
            let Some(Some(mut news)) = watching(|w| w.news.take()) else {
                return futures::future::pending().await;
            };
            while let Some(path) = news.next().await {
                if output.send(Message::Changed(path)).await.is_err() {
                    return;
                }
            }
            futures::future::pending().await
        })
    })
}

/// Watches just these folders.
fn watch_only(dirs: HashSet<PathBuf>) {
    use notify::Watcher;
    watching(|w| {
        let Some(watcher) = w.watcher.as_mut() else {
            return;
        };
        for gone in w.watched.difference(&dirs).cloned().collect::<Vec<_>>() {
            let _ = watcher.unwatch(&gone);
            w.watched.remove(&gone);
        }
        for new in dirs {
            if !w.watched.contains(&new) && watcher.watch(&new, notify::RecursiveMode::NonRecursive).is_ok() {
                w.watched.insert(new);
            }
        }
    });
}

static THUMBNAILING: std::sync::LazyLock<tokio::sync::Semaphore> =
    std::sync::LazyLock::new(|| tokio::sync::Semaphore::new(3));

impl Files {
    fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    // ---- windows

    fn open_window(&mut self, loc: Loc, select: Vec<PathBuf>, chooser: Option<Chooser>) -> T {
        self.new_window(loc, select, chooser).1
    }

    /// A window opened, and which it is.
    fn new_window(&mut self, loc: Loc, select: Vec<PathBuf>, chooser: Option<Chooser>) -> (window::Id, T) {
        let (id, opened) = window::open(window::Settings {
            size: if chooser.is_some() {
                Size::new(960.0, 620.0)
            } else {
                Size::new(1120.0, 700.0)
            },
            min_size: Some(Size::new(560.0, 360.0)),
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
        let tab_id = self.next_id();
        let mut tab = Tab::new(tab_id, loc);
        tab.select_after = select;
        self.windows.insert(
            id,
            Win {
                tabs: vec![tab],
                active: 0,
                size: Size::new(1120.0, 700.0),
                maximized: false,
                square: false,
                focused: true,
                cursor: Point::ORIGIN,
                menu: None,
                dialog: None,
                chooser,
                scroll_id: widget::Id::unique(),
                search_id: widget::Id::unique(),
                path_id: widget::Id::unique(),
                rename_id: widget::Id::unique(),
                field_id: widget::Id::unique(),
                name_id: widget::Id::unique(),
                band: None,
                drop_on: None,
                side: self.prefs.sidebar,
                resizing: None,
                drag_tab: None,
                spring: Default::default(),
                dragging: false,
            },
        );
        let focus_name = match self.windows.get(&id).and_then(|w| w.chooser.as_ref()) {
            Some(c) if matches!(c.choice.mode, portal::Mode::Save { .. }) => {
                let name = c.name.clone();
                let stem = name.rfind('.').filter(|&i| i > 0);
                let input = self.windows[&id].name_id.clone();
                Task::batch([
                    widget::text_input::focus(input.clone()),
                    match stem {
                        Some(i) => widget::text_input::select_range(input, 0, name[..i].chars().count()),
                        None => widget::text_input::select_all(input),
                    },
                ])
            }
            _ => none(),
        };
        (
            id,
            Task::batch([
                opened.map(|_| cosmic::action::none()),
                // Asked again once it's up, as libcosmic's frosted windows do:
                // the frost behind the glass keeps what's under unreadable.
                iced::window::enable_blur(id),
                self.load(id, tab_id),
                self.retitle(id),
                focus_name,
                self.rewatch(),
            ]),
        )
    }

    fn retitle(&self, id: window::Id) -> T {
        let Some(win) = self.windows.get(&id) else {
            return none();
        };
        let title = match &win.chooser {
            Some(chooser) if !chooser.choice.title.is_empty() => chooser.choice.title.clone(),
            _ => win.tab().loc.title(),
        };
        self.core.set_title(Some(id), title)
    }

    fn rewatch(&self) -> T {
        let mut dirs: HashSet<PathBuf> = HashSet::new();
        for win in self.windows.values() {
            for tab in &win.tabs {
                match &tab.loc {
                    Loc::Dir(dir) => {
                        dirs.insert(dir.clone());
                    }
                    Loc::Trash => {
                        dirs.extend(ops::trashes().into_iter().map(|t| t.join("files")));
                    }
                    // Read again with a reload: its listing is kept by the file's time.
                    Loc::Archive(..) => {}
                }
            }
        }
        watch_only(dirs);
        none()
    }

    // ---- reading folders

    fn load(&mut self, id: window::Id, tab_id: u64) -> T {
        let Some(tab) = self
            .windows
            .get_mut(&id)
            .and_then(|w| w.tabs.iter_mut().find(|t| t.id == tab_id))
        else {
            return none();
        };
        tab.generation += 1;
        tab.loading = true;
        tab.loading_since = Instant::now();
        let generation = tab.generation;
        let loc = tab.loc.clone();
        // A new listing: one still under way is for somewhere the tab has left.
        tab.listing = Listing(Arc::new(AtomicBool::new(false)));
        tab.read = Arc::default();
        let (stop, read) = (tab.listing.0.clone(), tab.read.clone());
        let listing = Task::future(async move {
            let listed = tokio::task::spawn_blocking(move || match loc {
                Loc::Dir(dir) => fs::list(&dir).map_err(|e| e.to_string()),
                Loc::Trash => Ok(ops::trash_list()),
                Loc::Archive(archive, inner) => archive::list(&archive, &inner, &stop, &read).map_err(|e| e.to_string()),
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            Message::Listed(id, tab_id, generation, Arc::new(listed))
        })
        .map(msg);
        // Drawn again then, to say it's still loading if it is.
        let shown = Task::future(async {
            tokio::time::sleep(LOADING_SHOWN).await;
            Message::Nothing
        })
        .map(msg);
        Task::batch([listing, shown])
    }

    /// The listing again: filtered, sorted, a search's finds by depth.
    fn arrange(&mut self, id: window::Id, tab_id: u64) {
        let prefs = self.prefs.clone();
        let Some(win) = self.windows.get_mut(&id) else {
            return;
        };
        // Only an Open dialog hides what's not of the type: saving, the
        // folder's other files are what a name must not clash with.
        let filter = win.chooser.as_ref().and_then(|c| {
            if !matches!(c.choice.mode, portal::Mode::Open { .. }) {
                return None;
            }
            let filter = c.choice.filters.get(c.filter?)?.clone();
            let directory = matches!(c.choice.mode, portal::Mode::Open { directory: true, .. });
            Some((filter, directory))
        });
        let folders_only = win
            .chooser
            .as_ref()
            .is_some_and(|c| matches!(c.choice.mode, portal::Mode::Open { directory: true, .. } | portal::Mode::SaveFiles { .. }));
        let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        let searching = tab.search.is_some();
        let root = tab.loc.dir().map(Path::to_owned);
        let items = tab.items();
        let mut shown: Vec<usize> = (0..items.len())
            .filter(|&i| {
                let e = &items[i];
                (prefs.hidden || !e.hidden || tab.loc == Loc::Trash)
                    && (!folders_only || e.dir)
                    && filter.as_ref().is_none_or(|(f, _)| f.passes(e))
            })
            .collect();
        let depth = |e: &Entry| {
            root.as_ref()
                .and_then(|r| e.path.strip_prefix(r).ok())
                .map_or(0, |p| p.components().count())
        };
        shown.sort_by(|&a, &b| {
            let (a, b) = (&items[a], &items[b]);
            let by_depth = if searching {
                depth(a).cmp(&depth(b))
            } else {
                std::cmp::Ordering::Equal
            };
            by_depth.then_with(|| fs::compare(a, b, prefs.sort, prefs.descending))
        });
        tab.shown = shown;
        // Fields apart, so the selection can change while the items are read.
        let items = match &tab.search {
            Some(search) => &search.found,
            None => &tab.entries,
        };
        let listed: HashSet<&Path> = items.iter().map(|e| e.path.as_path()).collect();
        tab.selected.retain(|p| listed.contains(p.as_path()));
    }

    fn arrange_all(&mut self) {
        let tabs: Vec<(window::Id, u64)> = self
            .windows
            .iter()
            .flat_map(|(id, w)| w.tabs.iter().map(|t| (*id, t.id)))
            .collect();
        for (id, tab) in tabs {
            self.arrange(id, tab);
        }
    }

    // ---- moving about

    fn go(&mut self, id: window::Id, loc: Loc, select: Vec<PathBuf>) -> T {
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        win.menu = None;
        let scroll_id = win.scroll_id.clone();
        let tab = win.tab_mut();
        if let Some(search) = tab.search.take() {
            search.stop.store(true, Relaxed);
        }
        tab.path_edit = None;
        tab.rename = None;
        if tab.loc != loc {
            let old = std::mem::replace(&mut tab.loc, loc);
            tab.back.push(old);
            tab.forward.clear();
            tab.entries.clear();
            tab.shown.clear();
            tab.selected.clear();
            tab.focus = None;
            tab.anchor = None;
            tab.scroll = 0.0;
        }
        tab.select_after = select;
        tab.error = None;
        let tab_id = tab.id;
        Task::batch([
            self.load(id, tab_id),
            self.retitle(id),
            self.rewatch(),
            iced::widget::scrollable::scroll_to(
                scroll_id,
                iced::widget::scrollable::AbsoluteOffset { x: Some(0.0), y: Some(0.0) },
            ),
        ])
    }

    fn step(&mut self, id: window::Id, back: bool) -> T {
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        let tab = win.tab_mut();
        let Some(loc) = (if back { tab.back.pop() } else { tab.forward.pop() }) else {
            return none();
        };
        let old = std::mem::replace(&mut tab.loc, loc.clone());
        if back {
            tab.forward.push(old.clone());
        } else {
            tab.back.push(old.clone());
        }
        if let Some(search) = tab.search.take() {
            search.stop.store(true, Relaxed);
        }
        tab.entries.clear();
        tab.shown.clear();
        tab.selected.clear();
        tab.path_edit = None;
        tab.rename = None;
        tab.scroll = 0.0;
        // Coming back out of a folder, it's the one picked.
        if let Loc::Dir(old) = &old
            && loc.dir().is_some_and(|d| old.parent() == Some(d))
        {
            tab.select_after = vec![old.clone()];
        }
        let tab_id = tab.id;
        let scroll_id = win.scroll_id.clone();
        Task::batch([
            self.load(id, tab_id),
            self.retitle(id),
            self.rewatch(),
            iced::widget::scrollable::scroll_to(
                scroll_id,
                iced::widget::scrollable::AbsoluteOffset { x: Some(0.0), y: Some(0.0) },
            ),
        ])
    }

    fn up(&mut self, id: window::Id) -> T {
        let Some(win) = self.windows.get(&id) else {
            return none();
        };
        match &win.tab().loc {
            Loc::Dir(dir) => match dir.parent() {
                Some(parent) => {
                    let (parent, dir) = (parent.to_owned(), dir.clone());
                    self.go(id, Loc::Dir(parent), vec![dir])
                }
                None => none(),
            },
            Loc::Trash => self.go(id, Loc::Dir(fs::home()), Vec::new()),
            // Out of the archive at its top, to its folder with it picked.
            Loc::Archive(archive, inner) => {
                let (archive, inner) = (archive.clone(), inner.clone());
                match inner.parent() {
                    Some(parent) => self.go(id, Loc::Archive(archive.clone(), parent.to_owned()), vec![archive.join(&inner)]),
                    None => {
                        let folder = archive.parent().map(Path::to_owned).unwrap_or_else(|| PathBuf::from("/"));
                        self.go(id, Loc::Dir(folder), vec![archive])
                    }
                }
            }
        }
    }

    fn new_tab(&mut self, id: window::Id, loc: Loc) -> T {
        let tab_id = self.next_id();
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        win.menu = None;
        let at = (win.active + 1).min(win.tabs.len());
        win.tabs.insert(at, Tab::new(tab_id, loc));
        win.active = at;
        Task::batch([self.load(id, tab_id), self.retitle(id), self.rewatch()])
    }

    fn close_tab(&mut self, id: window::Id, index: usize) -> T {
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        win.menu = None;
        if win.tabs.len() <= 1 {
            return self.close(id);
        }
        let tab = win.tabs.remove(index.min(win.tabs.len() - 1));
        if let Some(search) = tab.search {
            search.stop.store(true, Relaxed);
        }
        if win.active >= index && win.active > 0 {
            win.active -= 1;
        }
        Task::batch([self.retitle(id), self.rewatch(), self.pick_tab(id, None)])
    }

    /// The tab shown now: its scroll back where it was.
    fn pick_tab(&mut self, id: window::Id, index: Option<usize>) -> T {
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        if let Some(index) = index {
            win.active = index.min(win.tabs.len() - 1);
        }
        win.menu = None;
        let scroll = win.tab().scroll;
        let scroll_id = win.scroll_id.clone();
        Task::batch([
            self.retitle(id),
            iced::widget::scrollable::scroll_to(
                scroll_id,
                iced::widget::scrollable::AbsoluteOffset { x: Some(0.0), y: Some(scroll) },
            ),
            self.want_thumbs(id),
        ])
    }

    fn close(&mut self, id: window::Id) -> T {
        if let Some(win) = self.windows.get(&id)
            && let Some(chooser) = &win.chooser
        {
            portal::answer(chooser.choice.id, portal::Answer::Cancelled);
        }
        window::close(id)
    }

    // ---- what's in view

    /// The places in `shown` of the items in view (and a few beyond).
    pub fn in_view(&self, win: &Win) -> std::ops::Range<usize> {
        let tab = win.tab();
        let (row_h, per_row) = if self.prefs.grid {
            (CELL_H, win.columns())
        } else {
            (ROW_H, 1)
        };
        let first_row = ((tab.scroll - PAD).max(0.0) / row_h) as usize;
        let rows = (win.view_height() / row_h).ceil() as usize + 1;
        let start = first_row.saturating_sub(OVERSCAN) * per_row;
        let end = ((first_row + rows + OVERSCAN) * per_row).min(tab.shown.len());
        start.min(end)..end
    }

    fn want_thumbs(&mut self, id: window::Id) -> T {
        let Some(win) = self.windows.get(&id) else {
            return none();
        };
        let range = self.in_view(win);
        let tab = win.tab();
        // An archive's members aren't on the disk to be read.
        if tab.in_archive() {
            return none();
        }
        let wanted: Vec<(PathBuf, &'static str)> = range
            .filter_map(|i| tab.entry(i))
            .filter(|e| !e.dir && !self.thumbs.contains_key(&e.path) && !self.asked.contains(&e.path))
            .filter(|e| thumbs::can(e.mime))
            .map(|e| (e.path.clone(), e.mime))
            .collect();
        if self.thumbs.len() > 4000 {
            self.thumbs.clear();
            self.asked.clear();
        }
        let tasks: Vec<T> = wanted
            .into_iter()
            .map(|(path, mime)| {
                self.asked.insert(path.clone());
                // shortcut: a fast scroll through thousands of pictures queues them all; drop the
                // ones out of view at their turn if that ever shows.
                Task::future(async move {
                    let _turn = THUMBNAILING.acquire().await;
                    let for_thread = path.clone();
                    let picture = tokio::task::spawn_blocking(move || thumbs::get(&for_thread, mime))
                        .await
                        .ok()
                        .flatten()
                        .map(Arc::new);
                    Message::Thumb(path, picture)
                })
                .map(msg)
            })
            .collect();
        Task::batch(tasks)
    }

    /// Scrolls so the keyboard's place shows.
    fn reveal(&mut self, id: window::Id) -> T {
        let grid = self.prefs.grid;
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        let columns = win.columns();
        let height = win.view_height();
        let scroll_id = win.scroll_id.clone();
        let tab = win.tab_mut();
        let Some(index) = tab.focus.clone().and_then(|f| tab.index_of(&f)) else {
            return none();
        };
        let (top, h) = if grid {
            (PAD + (index / columns) as f32 * CELL_H, CELL_H)
        } else {
            (index as f32 * ROW_H, ROW_H)
        };
        let to = if top < tab.scroll {
            top
        } else if top + h > tab.scroll + height {
            top + h - height
        } else {
            return none();
        };
        tab.scroll = to.max(0.0);
        Task::batch([
            iced::widget::scrollable::scroll_to(
                scroll_id,
                iced::widget::scrollable::AbsoluteOffset { x: Some(0.0), y: Some(tab.scroll) },
            ),
            self.want_thumbs(id),
        ])
    }

    // ---- selecting

    fn press(&mut self, id: window::Id, index: usize) {
        let mods = self.modifiers;
        let Some(win) = self.windows.get_mut(&id) else {
            return;
        };
        win.menu = None;
        let save = win
            .chooser
            .as_ref()
            .is_some_and(|c| matches!(c.choice.mode, portal::Mode::Save { .. }));
        let tab = win.tab_mut();
        let Some(entry) = tab.entry(index) else {
            return;
        };
        let path = entry.path.clone();
        let (name, dir) = (entry.name.clone(), entry.dir);
        if tab.rename.as_ref().is_some_and(|(p, _)| *p != path) {
            tab.rename = None;
        }
        if mods.control() {
            if !tab.selected.remove(&path) {
                tab.selected.insert(path.clone());
            }
            tab.anchor = Some(path.clone());
        } else if mods.shift() {
            let anchor = tab
                .anchor
                .clone()
                .and_then(|a| tab.index_of(&a))
                .unwrap_or(index);
            let (from, to) = (anchor.min(index), anchor.max(index));
            tab.selected = (from..=to)
                .filter_map(|i| tab.entry(i).map(|e| e.path.clone()))
                .collect();
        } else if tab.selected.contains(&path) && tab.selected.len() > 1 {
            tab.pending_single = Some(path.clone());
            tab.anchor = Some(path.clone());
        } else {
            tab.selected = HashSet::from([path.clone()]);
            tab.anchor = Some(path.clone());
        }
        tab.focus = Some(path);
        if save
            && !dir
            && let Some(chooser) = win.chooser.as_mut()
        {
            chooser.name = name;
        }
    }

    fn select_band(&mut self, id: window::Id) {
        let grid = self.prefs.grid;
        let Some(win) = self.windows.get_mut(&id) else {
            return;
        };
        let columns = win.columns();
        let Some((start, now, before)) = win.band.clone() else {
            return;
        };
        let (top, bottom) = (start.y.min(now.y), start.y.max(now.y));
        let (left, right) = (start.x.min(now.x), start.x.max(now.x));
        let tab = win.tab_mut();
        let mut picked: HashSet<PathBuf> = before;
        for i in 0..tab.shown.len() {
            let hit = if grid {
                let (row, col) = (i / columns, i % columns);
                let x = PAD + col as f32 * CELL_W;
                let y = PAD + row as f32 * CELL_H;
                x < right && x + CELL_W > left && y < bottom && y + CELL_H > top
            } else {
                let y = i as f32 * ROW_H;
                y < bottom && y + ROW_H > top
            };
            if hit && let Some(entry) = tab.entry(i) {
                picked.insert(entry.path.clone());
            }
        }
        tab.selected = picked;
    }

    fn move_focus(&mut self, id: window::Id, key: &Named) -> T {
        let grid = self.prefs.grid;
        let shift = self.modifiers.shift();
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        let columns = if grid { win.columns() } else { 1 };
        let page = ((win.view_height() / if grid { CELL_H } else { ROW_H }) as usize).max(1) * columns;
        let tab = win.tab_mut();
        let len = tab.shown.len();
        if len == 0 {
            return none();
        }
        let now = tab.focus.clone().and_then(|f| tab.index_of(&f));
        let next = match (now, key) {
            (None, Named::End) => len - 1,
            (None, _) => 0,
            (Some(i), Named::ArrowDown) => (i + columns).min(len - 1),
            (Some(i), Named::ArrowUp) => i.saturating_sub(columns),
            (Some(i), Named::ArrowRight) if grid => (i + 1).min(len - 1),
            (Some(i), Named::ArrowLeft) if grid => i.saturating_sub(1),
            (Some(i), Named::PageDown) => (i + page).min(len - 1),
            (Some(i), Named::PageUp) => i.saturating_sub(page),
            (Some(_), Named::Home) => 0,
            (Some(_), Named::End) => len - 1,
            (Some(i), _) => i,
        };
        let Some(path) = tab.entry(next).map(|e| e.path.clone()) else {
            return none();
        };
        if shift {
            let anchor = tab
                .anchor
                .clone()
                .and_then(|a| tab.index_of(&a))
                .unwrap_or(next);
            let (from, to) = (anchor.min(next), anchor.max(next));
            tab.selected = (from..=to)
                .filter_map(|i| tab.entry(i).map(|e| e.path.clone()))
                .collect();
        } else {
            tab.selected = HashSet::from([path.clone()]);
            tab.anchor = Some(path.clone());
        }
        tab.focus = Some(path);
        if let Some(entry) = win.tab().entry(next).cloned()
            && let Some(chooser) = win.chooser.as_mut()
            && matches!(chooser.choice.mode, portal::Mode::Save { .. })
            && !entry.dir
        {
            chooser.name = entry.name;
        }
        self.reveal(id)
    }

    // ---- opening

    /// Opens what's selected: folders here (or in tabs, for several),
    /// files in their apps; in a dialog, the choice.
    fn activate(&mut self, id: window::Id) -> T {
        let Some(win) = self.windows.get(&id) else {
            return none();
        };
        let picked: Vec<Entry> = win.tab().selection().into_iter().cloned().collect();
        if win.chooser.is_some() {
            return match picked.as_slice() {
                [one] if one.dir && !self.choosing_folders(id) => self.go(id, Loc::Dir(one.path.clone()), Vec::new()),
                _ => self.accept(id),
            };
        }
        if win.tab().in_trash() {
            return none();
        }
        // Folders and archives are gone into; files are opened.
        let loc = win.tab().loc.clone();
        let mut places = Vec::new();
        let mut files = Vec::new();
        for entry in picked {
            match loc.entered(&entry) {
                // An archive whose type opens in another app now (made its
                // default): opened there, not gone into.
                Some(Loc::Archive(..)) if !entry.dir && !mime::ours(entry.mime) => files.push(entry.path),
                Some(place) => places.push(place),
                None => files.push(entry.path),
            }
        }
        let mut tasks = Vec::new();
        match places.as_slice() {
            [] => {}
            [one] if files.is_empty() && !self.modifiers.control() => {
                tasks.push(self.go(id, one.clone(), Vec::new()));
            }
            many => {
                for place in many {
                    tasks.push(self.new_tab(id, place.clone()));
                }
            }
        }
        // Disk images open as their mounted folder: mounted first if need be.
        let (images, mut files): (Vec<PathBuf>, Vec<PathBuf>) = files
            .into_iter()
            .partition(|f| {
                !matches!(loc, Loc::Archive(..))
                    && mount::Kind::of(f).is_some_and(mount::Kind::mounts_on_open)
                    && mime::ours(mime::detect(f))
            });
        for (i, image) in images.into_iter().enumerate() {
            let open = i == 0 && places.is_empty();
            match self.images.get(&image).and_then(|l| l.mounts().into_iter().next()) {
                Some(place) if open => tasks.push(self.go(id, Loc::Dir(place), Vec::new())),
                Some(_) => {}
                None => tasks.push(self.mount_image(id, image, false, open, false)),
            }
        }
        use std::os::unix::fs::PermissionsExt;
        // An executable program or script: asked whether to run it (the
        // first such; any others opened as files).
        let runnable = |f: &PathBuf| {
            !matches!(loc, Loc::Archive(..))
                && std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                && mime::can_run(mime::detect(f))
        };
        if let Some(at) = files.iter().position(runnable) {
            let path = files.remove(at);
            if let Some(win) = self.windows.get_mut(&id) {
                win.dialog = Some(Dialog::Run(path));
            }
        }
        if !files.is_empty() {
            tasks.push(match loc {
                // Out of the archive alone into the cache, then opened.
                Loc::Archive(archive, _) => {
                    let members = files.iter().map(|f| archive::member(&archive, f)).collect();
                    let to = archive::cache_for(&archive);
                    self.start(id, Op::Extract { archive, members, to, open: true })
                }
                _ => self.open_files(id, files),
            });
        }
        Task::batch(tasks)
    }

    /// The selection packed into an archive beside it, under the name its
    /// menu shows (`Format::offered_name`, made free).
    fn compress(&mut self, id: window::Id, format: archive::Format) -> T {
        let Some(win) = self.windows.get(&id) else {
            return none();
        };
        let tab = win.tab();
        let picked = tab.selection();
        let Some(folder) = tab.loc.dir() else {
            return none();
        };
        if picked.is_empty() {
            return none();
        }
        let names: Vec<&str> = picked.iter().map(|e| e.name.as_str()).collect();
        let one_file = matches!(picked.as_slice(), [one] if !one.dir);
        let name = format.offered_name(&names, one_file);
        let to = ops::free_name(&folder.join(format!("{name}.{}", format.extension())), false);
        let items = picked.iter().map(|e| e.path.clone()).collect();
        self.start(id, Op::Compress { items, to, format, options: Default::default(), replace: false })
    }

    /// An image mounted, all of what's in it (`Loop::everything`).
    fn mount_image(&mut self, id: window::Id, image: PathBuf, writable: bool, open: bool, keep: bool) -> T {
        Task::future(async move {
            let result = async {
                let lo = mount::attach(&image, writable).await?;
                mount::mount(&lo, &lo.everything()).await
            }
            .await;
            Message::Mounted { win: id, image, result, open, keep }
        })
        .map(msg)
    }

    /// The Run dialog answered: the file run where it is, run in a
    /// terminal, or shown.
    fn run(&mut self, id: window::Id, how: RunHow) -> T {
        let Some(Dialog::Run(path)) = self.windows.get_mut(&id).and_then(|w| w.dialog.take()) else {
            return none();
        };
        let dir = path.parent().map(Path::to_owned);
        let program = path.to_string_lossy().into_owned();
        match how {
            RunHow::Run => {
                crate::backend::spawn_in(dir.as_deref(), &program, &[], &[]);
                none()
            }
            RunHow::Terminal => {
                crate::backend::spawn_in(dir.as_deref(), "ghostty", &["--wait-after-command=true", "-e", &program], &[]);
                none()
            }
            RunHow::Show if mount::Kind::of(&path).is_some() => self.mount_image(id, path, false, true, false),
            RunHow::Show => self.open_files(id, vec![path]),
        }
    }

    /// A mounted image unmounted, its loop device let go.
    fn unmount_image(&mut self, id: window::Id, image: &Path) -> T {
        let Some(lo) = self.images.get(image).cloned() else {
            return none();
        };
        Task::future(async move {
            let places = lo.mounts();
            let result = mount::detach(&lo).await;
            Message::Unmounted(id, lo.image, places, result)
        })
        .map(msg)
    }

    /// What's mounted, read again from udisks.
    fn read_images() -> T {
        Task::future(async { Message::Images(mount::loops().await.unwrap_or_default()) }).map(msg)
    }

    /// What the Compress dialog packs, counted off the UI thread.
    fn count(id: window::Id, items: Vec<PathBuf>) -> T {
        let key = items.first().cloned().unwrap_or_default();
        Task::future(async move {
            let counted = tokio::task::spawn_blocking(move || archive::count(&items).ok()).await.ok().flatten();
            Message::Counted(id, key, counted)
        })
        .map(msg)
    }

    fn choosing_folders(&self, id: window::Id) -> bool {
        self.windows.get(&id).and_then(|w| w.chooser.as_ref()).is_some_and(|c| {
            matches!(c.choice.mode, portal::Mode::Open { directory: true, .. } | portal::Mode::SaveFiles { .. })
        })
    }

    /// Files in their default apps, grouped so each app starts once; a
    /// type nothing opens asks.
    fn open_files(&mut self, id: window::Id, files: Vec<PathBuf>) -> T {
        let mut by_app: Vec<(App, Vec<PathBuf>)> = Vec::new();
        let mut orphans = Vec::new();
        for file in files {
            let mime = mime::detect(&file);
            match mime::default_app(mime) {
                Some(app) => match by_app.iter_mut().find(|(a, _)| a.id == app.id) {
                    Some((_, list)) => list.push(file),
                    None => by_app.push((app, vec![file])),
                },
                None => orphans.push(file),
            }
        }
        for (app, files) in by_app {
            app.open(&files);
        }
        if orphans.is_empty() {
            none()
        } else {
            self.open_with(id, orphans)
        }
    }

    fn open_with(&mut self, id: window::Id, files: Vec<PathBuf>) -> T {
        if files.is_empty() {
            return none();
        }
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        win.menu = None;
        win.dialog = Some(Dialog::OpenWith(OpenForm::new(files)));
        // Typing finds an app.
        widget::text_input::focus(win.field_id.clone())
    }

    /// The Open With dialog's answer: the files opened with the app picked
    /// (as itself), or the command as typed; made the type's default for
    /// every app if asked, a command kept as an app of its own for it.
    fn open_as_asked(&mut self, form: OpenForm) -> T {
        let app = form.as_is();
        match app {
            Some(app) => app.open(&form.files),
            None => crate::backend::apps::run_on(form.command.trim(), form.terminal, &form.files),
        }
        let (Some(mime), true) = (form.mime, form.always) else {
            return none();
        };
        match form.make_default() {
            Ok(name) => self.notify(format!("Every {} opens with {name} now", mime::spoken(mime))),
            Err(err) => self.notify(format!("Couldn't make it the default: {err}")),
        }
    }

    // ---- the dialog's answer

    fn accept(&mut self, id: window::Id) -> T {
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        let Some(chooser) = win.chooser.as_ref() else {
            return none();
        };
        let here = win.tab().loc.dir().map(Path::to_owned);
        let picked: Vec<Entry> = win.tab().selection().into_iter().cloned().collect();
        let files: Vec<PathBuf> = match &chooser.choice.mode {
            portal::Mode::Open { directory: true, .. } => match picked.as_slice() {
                [] => here.into_iter().collect(),
                some => some.iter().filter(|e| e.dir).map(|e| e.path.clone()).collect(),
            },
            portal::Mode::Open { multiple, .. } => {
                let files: Vec<PathBuf> = picked.iter().filter(|e| !e.dir).map(|e| e.path.clone()).collect();
                if *multiple {
                    files
                } else {
                    files.into_iter().take(1).collect()
                }
            }
            portal::Mode::Save { .. } => {
                let name = chooser.name.trim();
                match (&here, name.is_empty() || name.contains('/')) {
                    (Some(here), false) => vec![here.join(name)],
                    _ => Vec::new(),
                }
            }
            portal::Mode::SaveFiles { names } => {
                let folder = match picked.as_slice() {
                    [one] if one.dir => Some(one.path.clone()),
                    _ => here,
                };
                folder
                    .map(|f| names.iter().map(|n| f.join(n)).collect())
                    .unwrap_or_default()
            }
        };
        if files.is_empty() {
            return none();
        }
        let saving = !matches!(chooser.choice.mode, portal::Mode::Open { .. });
        let taken: Vec<PathBuf> = files.iter().filter(|f| f.exists()).cloned().collect();
        if saving && !taken.is_empty() && !matches!(win.dialog, Some(Dialog::Overwrite(_))) {
            win.dialog = Some(Dialog::Overwrite(taken));
            return none();
        }
        let filter = chooser.filter.and_then(|i| chooser.choice.filters.get(i).cloned());
        portal::answer(chooser.choice.id, portal::Answer::Chosen { files, filter });
        win.chooser = None;
        window::close(id)
    }

    // ---- doing things to files

    fn start(&mut self, id: window::Id, op: Op) -> T {
        let job = self.next_id();
        let stop = Arc::new(AtomicBool::new(false));
        self.jobs.push(Job {
            id: job,
            op: op.clone(),
            progress: ops::Progress::default(),
            stop: stop.clone(),
            win: id,
        });
        let (tx, rx) = futures::channel::mpsc::unbounded();
        std::thread::spawn(move || {
            let mut told = Instant::now();
            let outcome = ops::run(&op, &stop, &mut |progress| {
                if told.elapsed() > Duration::from_millis(100) {
                    told = Instant::now();
                    let _ = tx.unbounded_send(OpEvent::Progress(progress));
                }
            });
            let _ = tx.unbounded_send(OpEvent::Done(Arc::new(outcome)));
        });
        Task::run(rx, move |event| msg(Message::Op(job, event)))
    }

    /// A line in the status bar for 8 s.
    fn notify(&mut self, text: String) -> T {
        let serial = self.next_id();
        self.notice = Some((text, serial));
        Task::future(async move {
            tokio::time::sleep(Duration::from_secs(8)).await;
            Message::NoticeGone(serial)
        })
        .map(msg)
    }

    fn here(&self, id: window::Id) -> Option<PathBuf> {
        self.windows.get(&id)?.tab().loc.dir().map(Path::to_owned)
    }

    fn act(&mut self, id: window::Id, act: Act) -> T {
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        win.menu = None;
        let selected = win.tab().selected_paths();
        let here = win.tab().loc.dir().map(Path::to_owned);
        let in_trash = win.tab().in_trash();
        let loc = win.tab().loc.clone();
        let places: Vec<Loc> = win.tab().selection().iter().filter_map(|e| loc.entered(e)).collect();
        match act {
            // A read-only folder: nothing made, changed or removed in it.
            Act::Cut
            | Act::Paste
            | Act::Rename
            | Act::Trash
            | Act::Delete
            | Act::NewFolder
            | Act::CompressAs(_)
            | Act::ExtractNew
            | Act::ExtractHere
                if !win.tab().writable =>
            {
                none()
            }
            // An archive is read only: what would change it, or take its
            // members' paths for real ones, does nothing there.
            Act::OpenWith
            | Act::OpenWithApp(_)
            | Act::Cut
            | Act::Copy
            | Act::Paste
            | Act::CopyPath
            | Act::Rename
            | Act::Trash
            | Act::Delete
            | Act::NewFolder
            | Act::Terminal
            | Act::CompressAs(_)
            | Act::CompressOther
            | Act::ExtractNew
            | Act::ExtractHere
            | Act::ExtractOther
            | Act::Mount(_)
            | Act::MountOther
            | Act::OpenMount
            | Act::Unmount
                if win.tab().in_archive() =>
            {
                none()
            }
            Act::Open => self.activate(id),
            Act::OpenWith => self.open_with(id, selected),
            Act::OpenWithApp(app) => {
                let kind = selected.first().map_or(mime::UNKNOWN, |f| mime::detect(f));
                if let Some(app) = mime::apps_for(kind).into_iter().chain(mime::all_openers()).find(|a| a.id == app) {
                    app.open(&selected);
                }
                none()
            }
            Act::OpenInTab => Task::batch(places.into_iter().map(|p| self.new_tab(id, p)).collect::<Vec<_>>()),
            Act::OpenInWindow => {
                Task::batch(places.into_iter().map(|p| self.open_window(p, Vec::new(), None)).collect::<Vec<_>>())
            }
            Act::CompressAs(format) => self.compress(id, format),
            Act::CompressOther => {
                let Some(here) = here else {
                    return none();
                };
                let picked = win.tab().selection();
                if picked.is_empty() {
                    return none();
                }
                let one_file = matches!(picked.as_slice(), [one] if !one.dir);
                let names = picked.iter().map(|e| e.name.clone()).collect();
                let items: Vec<PathBuf> = picked.iter().map(|e| e.path.clone()).collect();
                // A read-only folder can't take it: Home, to start with.
                let save_in = if win.tab().writable { here } else { fs::home() };
                win.dialog = Some(Dialog::Compress(CompressForm::new(items.clone(), names, one_file, save_in)));
                Self::count(id, items)
            }
            Act::ExtractNew | Act::ExtractHere => {
                let (Some(to), Some(archive)) = (here, one_archive(win)) else {
                    return none();
                };
                let folder = (act == Act::ExtractNew).then(|| archive::stem(&archive));
                let taken = archive::Taken::KeepBoth;
                self.start(id, Op::Unpack { archive, to, folder, taken, show: false, trash: false })
            }
            Act::Mount(writable) => match one_image(win) {
                Some(image) => self.mount_image(id, image, writable, false, false),
                None => none(),
            },
            Act::MountOther => {
                let Some(image) = one_image(win) else {
                    return none();
                };
                let kind = mount::Kind::of(&image).unwrap_or(mount::Kind::Disk);
                let size = std::fs::metadata(&image).map_or(0, |m| m.len());
                win.dialog = Some(Dialog::Mount(MountForm {
                    image: image.clone(),
                    kind,
                    size,
                    probe: None,
                    checked: Vec::new(),
                    writable: false,
                    open: true,
                    keep: false,
                }));
                Task::future(async move {
                    let probe = mount::attach(&image, false).await;
                    Message::Probed(id, image, probe)
                })
                .map(msg)
            }
            Act::Properties => {
                let target = match win.tab().selection().as_slice() {
                    [one] => Some(one.path.clone()),
                    [] => here.clone(),
                    _ => None,
                };
                match target {
                    Some(path) if !win.tab().in_archive() => self.open_props(path, false),
                    _ => none(),
                }
            }
            Act::DriveProps(place) => self.open_props(place, true),
            Act::OpenMount => {
                let place = one_image(win).and_then(|image| self.images.get(&image)?.mounts().into_iter().next());
                match place {
                    Some(place) => self.go(id, Loc::Dir(place), Vec::new()),
                    None => none(),
                }
            }
            Act::Unmount => match one_image(win) {
                Some(image) => self.unmount_image(id, &image),
                None => none(),
            },
            Act::ExtractOther => {
                let Some(path) = one_archive(win) else {
                    return none();
                };
                let form = ExtractForm::new(path.clone());
                let stop = form.counting.0.clone();
                win.dialog = Some(Dialog::Extract(form));
                Task::future(async move {
                    let at = path.clone();
                    let counted = tokio::task::spawn_blocking(move || archive::summary(&at, &stop).ok())
                        .await
                        .ok()
                        .flatten();
                    Message::Counted(id, path, counted)
                })
                .map(msg)
            }
            Act::Extract => {
                let Loc::Archive(archive, _) = loc else {
                    return none();
                };
                let tab = win.tab();
                let picked = if selected.is_empty() {
                    (0..tab.shown.len()).filter_map(|i| tab.entry(i).map(|e| e.path.clone())).collect()
                } else {
                    selected
                };
                let members = picked.iter().map(|p| archive::member(&archive, p)).collect();
                let to = archive.parent().map(Path::to_owned).unwrap_or_else(|| PathBuf::from("/"));
                self.start(id, Op::Extract { archive, members, to, open: false })
            }
            Act::PlaceInTab(path) => self.new_tab(id, Loc::Dir(path)),
            Act::Cut | Act::Copy if !selected.is_empty() => {
                let cut = act == Act::Cut;
                let count = selected.len();
                Task::batch([
                    iced::clipboard::write_data(FileList { paths: selected, cut }),
                    self.notify(format!(
                        "{} {} to paste",
                        if cut { "Cut" } else { "Copied" },
                        if count == 1 { "1 item".to_owned() } else { format!("{count} items") }
                    )),
                ])
            }
            Act::Cut | Act::Copy => none(),
            Act::Paste => iced::clipboard::read_data::<FileList>().map(move |data| msg(Message::Paste(id, data))),
            Act::CopyLocation => {
                let text = match &win.tab().loc {
                    Loc::Dir(dir) => dir.to_string_lossy().into_owned(),
                    // Inside an archive: the archive's path and the folder in it.
                    Loc::Archive(archive, inner) => archive.join(inner).to_string_lossy().into_owned(),
                    Loc::Trash => return none(),
                };
                let notice = self.notify(format!("Copied the path to “{}”", ops::name(Path::new(&text))));
                Task::batch([iced::clipboard::write(text), notice])
            }
            Act::CopyPath => {
                let text = if selected.is_empty() {
                    here.map(|h| h.to_string_lossy().into_owned()).unwrap_or_default()
                } else {
                    selected.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n")
                };
                iced::clipboard::write(text)
            }
            Act::Rename => {
                let Some(entry) = win.tab().selection().first().map(|e| (*e).clone()) else {
                    return none();
                };
                if in_trash {
                    return none();
                }
                self.begin_rename(id, entry.path, entry.name, entry.dir)
            }
            Act::Trash if !selected.is_empty() && !in_trash => self.start(id, Op::Trash(selected)),
            Act::Trash | Act::Delete if !selected.is_empty() => {
                win.dialog = Some(Dialog::Delete(selected));
                none()
            }
            Act::Trash | Act::Delete => none(),
            Act::Restore if !selected.is_empty() => self.start(id, Op::Restore(selected)),
            Act::Restore => none(),
            Act::EmptyTrash => {
                win.dialog = Some(Dialog::EmptyTrash);
                none()
            }
            Act::NewFolder => {
                let Some(here) = here else {
                    return none();
                };
                let path = ops::free_name(&here.join("New Folder"), false);
                match std::fs::create_dir(&path) {
                    Ok(()) => {
                        self.undo = Some(Undo::Created(path.clone()));
                        let tab = self.windows.get_mut(&id).map(|w| w.tab_mut());
                        if let Some(tab) = tab {
                            tab.select_after = vec![path.clone()];
                            tab.rename_after = Some(path);
                            let tab_id = tab.id;
                            return self.load(id, tab_id);
                        }
                        none()
                    }
                    Err(err) => self.notify(format!("Cannot make a folder here: {err}")),
                }
            }
            Act::SelectAll => {
                let tab = win.tab_mut();
                tab.selected = (0..tab.shown.len()).filter_map(|i| tab.entry(i).map(|e| e.path.clone())).collect();
                none()
            }
            Act::Terminal => {
                let dir = match win.tab().selection().as_slice() {
                    [one] if one.dir => Some(one.path.clone()),
                    _ => here,
                };
                if let Some(dir) = dir {
                    crate::backend::spawn_in(Some(&dir), "ghostty", &["+new-window"], &[]);
                }
                none()
            }
            Act::ToggleHidden => {
                self.prefs.hidden = !self.prefs.hidden;
                self.prefs.save();
                self.arrange_all();
                self.want_thumbs(id)
            }
            Act::Grid(grid) => {
                self.prefs.grid = grid;
                self.prefs.save();
                Task::batch([self.want_thumbs(id), self.reveal(id)])
            }
            Act::Sort(sort) => {
                if self.prefs.sort == sort {
                    self.prefs.descending = !self.prefs.descending;
                } else {
                    self.prefs.sort = sort;
                    // Newest and biggest first, names A to Z.
                    self.prefs.descending = matches!(sort, Sort::Modified | Sort::Size);
                }
                self.prefs.save();
                self.arrange_all();
                self.want_thumbs(id)
            }
            Act::Bookmark(path, on) => {
                if let Err(err) = fs::set_bookmark(&path, on) {
                    return self.notify(format!("Cannot change the bookmarks: {err}"));
                }
                self.refresh_places()
            }
            Act::Undo => match self.undo.take() {
                Some(undo) => self.start(id, undo.op()),
                None => none(),
            },
            Act::ShowLocation => {
                let Some(entry) = win.tab().selection().first().map(|e| e.path.clone()) else {
                    return none();
                };
                let parent = entry.parent().map(Path::to_owned).unwrap_or_default();
                self.go(id, Loc::Dir(parent), vec![entry])
            }
            Act::NewWindow => {
                let loc = win.tab().loc.clone();
                self.open_window(loc, Vec::new(), None)
            }
            Act::Reload => {
                let tab_id = win.tab().id;
                self.load(id, tab_id)
            }
            Act::CloseTab(index) => self.close_tab(id, index),
            Act::CloseOthers(index) => {
                let keep = win.tabs.remove(index);
                for tab in win.tabs.drain(..) {
                    if let Some(search) = tab.search {
                        search.stop.store(true, Relaxed);
                    }
                }
                win.tabs.push(keep);
                win.active = 0;
                Task::batch([self.retitle(id), self.rewatch(), self.pick_tab(id, None)])
            }
        }
    }

    fn begin_rename(&mut self, id: window::Id, path: PathBuf, name: String, dir: bool) -> T {
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        win.tab_mut().rename = Some((path, name.clone()));
        let input = win.rename_id.clone();
        // The name without its extension, as other desktops pick it.
        let stem = (!dir).then(|| name.rfind('.')).flatten().filter(|&i| i > 0);
        Task::batch([
            widget::text_input::focus(input.clone()),
            match stem {
                Some(i) => widget::text_input::select_range(input, 0, name[..i].chars().count()),
                None => widget::text_input::select_all(input),
            },
            self.reveal(id),
        ])
    }

    fn finish_rename(&mut self, id: window::Id) -> T {
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        let Some((path, name)) = win.tab_mut().rename.take() else {
            return none();
        };
        let name = name.trim();
        if name.is_empty() || name == ops::name(&path) {
            return none();
        }
        if name.contains('/') || name == "." || name == ".." {
            return self.notify(format!("“{name}” can't be a name"));
        }
        let to = path.with_file_name(name);
        if std::fs::symlink_metadata(&to).is_ok() {
            return self.notify(format!("There's already a “{name}” here"));
        }
        match std::fs::rename(&path, &to) {
            Ok(()) => {
                // A new folder renamed straight away is still just new.
                self.undo = match self.undo.take() {
                    Some(Undo::Created(made)) if made == path => Some(Undo::Created(to.clone())),
                    _ => Some(Undo::Renamed(path, to.clone())),
                };
                let tab = self.windows.get_mut(&id).map(|w| w.tab_mut());
                if let Some(tab) = tab {
                    tab.select_after = vec![to.clone()];
                    tab.focus = Some(to);
                    let tab_id = tab.id;
                    return self.load(id, tab_id);
                }
                none()
            }
            Err(err) => self.notify(format!("Cannot rename: {err}")),
        }
    }

    /// Copies or moves: a move where it stays on its disk (or with Shift),
    /// a copy across disks (or with Ctrl), as other desktops do.
    fn drop_files(&mut self, id: window::Id, target: PathBuf, files: FileList, action: DndAction) -> T {
        use std::os::unix::fs::MetadataExt;
        // Members of an archive (dragged out of one) are no files yet.
        let (members, sources): (Vec<PathBuf>, Vec<PathBuf>) = files
            .paths
            .into_iter()
            .filter(|p| *p != target && p.parent() != Some(target.as_path()))
            .partition(|p| !p.exists() && archive::split(p).is_some());
        // Onto the Trash: trashed, as Delete does (not moved into its folder).
        if target == ops::home_trash() {
            return if sources.is_empty() { none() } else { self.start(id, Op::Trash(sources)) };
        }
        if !target.is_dir() || ops::in_trash(&target) {
            return none();
        }
        let mut tasks = Vec::new();
        // Extracted there, an archive at a time.
        let mut by_archive: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        for (archive, member) in members.iter().filter_map(|m| archive::split(m)) {
            match by_archive.iter_mut().find(|(a, _)| *a == archive) {
                Some((_, list)) => list.push(member),
                None => by_archive.push((archive, vec![member])),
            }
        }
        for (archive, members) in by_archive {
            tasks.push(self.start(id, Op::Extract { archive, members, to: target.clone(), open: false }));
        }
        if !sources.is_empty() {
            let dev = std::fs::metadata(&target).map(|m| m.dev()).ok();
            let same_disk = sources
                .iter()
                .all(|s| std::fs::symlink_metadata(s).map(|m| m.dev()).ok() == dev);
            // From a folder that can't lose them (a read-only drive, another
            // user's), they're copied, whatever the drag asked.
            let movable = sources.iter().all(|s| s.parent().is_some_and(fs::writable));
            let moving = if self.modifiers.control() || !action.contains(DndAction::Move) || !movable {
                false
            } else {
                self.modifiers.shift() || same_disk
            };
            tasks.push(if moving {
                self.start(id, Op::Move(sources, target))
            } else {
                self.start(id, Op::Copy(sources, target))
            });
        }
        Task::batch(tasks)
    }

    fn refresh_places(&self) -> T {
        Task::future(async {
            let read = tokio::task::spawn_blocking(|| (fs::bookmarks(), fs::drives(), !ops::trash_is_empty()))
                .await
                .unwrap_or_default();
            Message::Places(Arc::new(read))
        })
        .map(msg)
    }

    fn escape(&mut self, id: window::Id) -> T {
        // A drag from here going: called off, nothing dropped. The
        // compositor ends it when its source goes.
        if self.windows.values().any(|w| w.dragging) {
            self.windows.values_mut().for_each(Win::end_drag);
            return iced::runtime::dnd::end_dnd();
        }
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        if win.menu.take().is_some() {
            return none();
        }
        if let Some(dialog) = win.dialog.take() {
            return match dialog {
                Dialog::Mount(form) => form.release(),
                _ => none(),
            };
        }
        let tab = win.tab_mut();
        if tab.rename.take().is_some() || tab.path_edit.take().is_some() {
            return none();
        }
        if let Some(search) = tab.search.take() {
            search.stop.store(true, Relaxed);
            let tab_id = tab.id;
            self.arrange(id, tab_id);
            return none();
        }
        if win.chooser.is_some() {
            return self.close(id);
        }
        win.tab_mut().selected.clear();
        none()
    }

    /// The menu key's menu: at the keyboard's item, else in the folder.
    fn key_menu(&mut self, id: window::Id) -> T {
        let grid = self.prefs.grid;
        let Some(win) = self.windows.get_mut(&id) else {
            return none();
        };
        let columns = win.columns();
        let left = win.sidebar();
        let tab = win.tab();
        let top = TITLE_H + TOOL_H + if grid { 0.0 } else { HEADER_H };
        let focused = tab.focus.clone().and_then(|f| tab.index_of(&f)).filter(|_| !tab.selected.is_empty());
        let at = match focused {
            Some(i) if grid => Point::new(
                left + PAD + (i % columns) as f32 * CELL_W + CELL_W / 2.0,
                top + PAD + (i / columns) as f32 * CELL_H - tab.scroll + CELL_H / 2.0,
            ),
            Some(i) => Point::new(left + 120.0, top + (i as f32 + 0.8) * ROW_H - tab.scroll),
            None => Point::new(left + 60.0, top + 40.0),
        };
        let kind = if focused.is_some() { MenuKind::Items } else { MenuKind::Background };
        win.menu = Some(Menu { at, kind, sub: None });
        none()
    }

    fn key(&mut self, id: window::Id, key: Key, mods: Modifiers, captured: bool) -> T {
        let (ctrl, shift, alt) = (mods.control(), mods.shift(), mods.alt());
        let char = match &key {
            Key::Character(c) => Some(c.to_lowercase()),
            _ => None,
        };
        let c = char.as_deref();
        // Whatever has the keyboard.
        match (&key, c) {
            (Key::Named(Named::Escape), _) => return self.escape(id),
            (_, Some("t")) if ctrl => {
                let loc = self.windows.get(&id).map(|w| w.tab().loc.clone()).unwrap_or(Loc::Dir(fs::home()));
                return self.new_tab(id, loc);
            }
            (_, Some("w")) if ctrl => {
                let active = self.windows.get(&id).map_or(0, |w| w.active);
                return self.close_tab(id, active);
            }
            (_, Some("n")) if ctrl && shift => return self.act(id, Act::NewFolder),
            (_, Some("n")) if ctrl => return self.act(id, Act::NewWindow),
            (Key::Named(Named::Tab), _) | (Key::Named(Named::PageDown | Named::PageUp), _) if ctrl => {
                let Some(win) = self.windows.get(&id) else {
                    return none();
                };
                let n = win.tabs.len();
                let back = shift || key == Key::Named(Named::PageUp);
                let next = if back { (win.active + n - 1) % n } else { (win.active + 1) % n };
                return self.pick_tab(id, Some(next));
            }
            (_, Some("l")) if ctrl => return self.update(Message::EditPath(id)),
            (_, Some("f")) if ctrl => {
                return self
                    .windows
                    .get(&id)
                    .map_or_else(none, |w| widget::text_input::focus(w.search_id.clone()));
            }
            (_, Some("h")) if ctrl => return self.act(id, Act::ToggleHidden),
            (_, Some("1")) if ctrl => return self.act(id, Act::Grid(false)),
            (_, Some("2")) if ctrl => return self.act(id, Act::Grid(true)),
            (_, Some("r")) if ctrl => return self.act(id, Act::Reload),
            (Key::Named(Named::F5), _) => return self.act(id, Act::Reload),
            (Key::Named(Named::ArrowLeft), _) if alt => return self.step(id, true),
            (Key::Named(Named::ArrowRight), _) if alt => return self.step(id, false),
            (Key::Named(Named::ArrowUp), _) if alt => return self.up(id),
            (Key::Named(Named::Home), _) if alt => return self.go(id, Loc::Dir(fs::home()), Vec::new()),
            _ => {}
        }
        if captured {
            return none();
        }
        match (&key, c) {
            (_, Some("a")) if ctrl => self.act(id, Act::SelectAll),
            (_, Some("c")) if ctrl && shift => self.act(id, Act::CopyPath),
            (_, Some("c")) if ctrl => self.act(id, Act::Copy),
            (_, Some("x")) if ctrl => self.act(id, Act::Cut),
            (_, Some("v")) if ctrl => self.act(id, Act::Paste),
            (_, Some("z")) if ctrl => self.act(id, Act::Undo),
            (Key::Named(Named::F2), _) => self.act(id, Act::Rename),
            (Key::Named(Named::ContextMenu), _) | (Key::Named(Named::F10), _) if shift || key == Key::Named(Named::ContextMenu) => {
                self.key_menu(id)
            }
            (Key::Named(Named::Delete), _) if shift => self.act(id, Act::Delete),
            (Key::Named(Named::Delete), _) => self.act(id, Act::Trash),
            (Key::Named(Named::Enter), _) if alt && self.windows.get(&id).is_some_and(|w| w.dialog.is_none()) => {
                return self.act(id, Act::Properties);
            }
            (Key::Named(Named::Enter), _) => {
                let open = self.windows.get(&id).is_some_and(|w| w.dialog.is_none());
                if open { self.activate(id) } else { self.update(Message::DialogConfirm(id)) }
            }
            (Key::Named(Named::Backspace), _) => self.up(id),
            (
                Key::Named(
                    named @ (Named::ArrowUp
                    | Named::ArrowDown
                    | Named::ArrowLeft
                    | Named::ArrowRight
                    | Named::Home
                    | Named::End
                    | Named::PageUp
                    | Named::PageDown),
                ),
                _,
            ) => {
                let named = *named;
                self.move_focus(id, &named)
            }
            (Key::Character(typed), _) if !ctrl && !alt && !mods.logo() => {
                // Typing searches, as in GNOME's Files.
                let Some(win) = self.windows.get(&id) else {
                    return none();
                };
                if win.dialog.is_some() {
                    return none();
                }
                let query = win.tab().search.as_ref().map(|s| s.query.clone()).unwrap_or_default() + typed;
                let input = win.search_id.clone();
                Task::batch([
                    self.update(Message::SearchInput(id, query)),
                    widget::text_input::focus(input.clone()),
                    widget::text_input::move_cursor_to_end(input),
                ])
            }
            _ => none(),
        }
    }
}

impl cosmic::Application for Files {
    type Executor = iced::executor::Default;
    type Flags = Start;
    type Message = Message;
    const APP_ID: &'static str = APP_ID;

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn init(mut core: app::Core, start: Start) -> (Self, T) {
        // What an earlier run opened from archives, cleared off the UI thread.
        std::thread::spawn(archive::sweep_cache);
        // Its windows ask for their own frost (open_window); none from libcosmic.
        core.set_auto_blur(Default::default());
        let mut files = Files {
            core,
            windows: BTreeMap::new(),
            prefs: Prefs::load(),
            modifiers: Modifiers::empty(),
            thumbs: HashMap::new(),
            asked: HashSet::new(),
            unpacked: HashMap::new(),
            images: HashMap::new(),
            passing: HashSet::new(),
            props: BTreeMap::new(),
            jobs: Vec::new(),
            undo: None,
            notice: None,
            places: fs::places(),
            bookmarks: Vec::new(),
            drives: Vec::new(),
            trash_full: false,
            next: 0,
            reloads: HashSet::new(),
        };
        let mut tasks = vec![
            crate::ui::text::load_font().map(|()| msg(Message::Font)),
            files.refresh_places(),
            Task::future(async {
                let _ = tokio::task::spawn_blocking(|| {
                    mime::reload();
                    file_icons::load();
                })
                .await;
                Message::Nothing
            })
            .map(msg),
        ];
        if let Some(open) = start.open {
            tasks.push(files.update(Message::Bus(portal::Request::Open(open))));
        }
        tasks.push(Self::read_images());
        (files, Task::batch(tasks))
    }

    fn style(&self) -> Option<iced::theme::Style> {
        Some(iced::theme::Style {
            background_color: iced::Color::TRANSPARENT,
            text_color: iced::Color::WHITE,
            icon_color: iced::Color::WHITE,
        })
    }

    fn on_close_requested(&self, id: window::Id) -> Option<Message> {
        Some(Message::Closed(id))
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            portal::serve().map(Message::Bus),
            watch(),
            automount(),
            event::listen_with(|event, status, id| match event {
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                    Some(Message::Key(id, key, modifiers, status == event::Status::Captured))
                }
                iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                    Some(Message::Modifiers(modifiers))
                }
                iced::Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::Cursor(id, position)),
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Message::Released(id)),
                iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Back)) => Some(Message::Back(id)),
                iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Forward)) => Some(Message::Forward(id)),
                iced::Event::Window(window::Event::Resized(size)) => Some(Message::Resized(id, size)),
                iced::Event::Window(window::Event::Focused) => Some(Message::Focus(id, true)),
                iced::Event::Window(window::Event::Unfocused) => Some(Message::Focus(id, false)),
                iced::Event::PlatformSpecific(event::PlatformSpecific::Wayland(
                    event::wayland::Event::Window(event::wayland::WindowEvent::WindowState(state)),
                )) => {
                    use cosmic::cctk::sctk::reexports::csd_frame::WindowState as S;
                    let maximized = state.intersects(S::MAXIMIZED | S::FULLSCREEN);
                    Some(Message::Maximized(id, maximized, maximized || state.intersects(S::TILED)))
                }
                _ => None,
            }),
        ];
        // While a listing runs: drawn again now and then, its bar moving.
        if self.windows.values().any(|w| w.tabs.iter().any(|t| t.loading)) {
            subscriptions.push(iced::time::every(Duration::from_millis(250)).map(|_| Message::Nothing));
        }
        if self.windows.values().any(|w| w.spring.waiting()) {
            subscriptions.push(iced::time::every(crate::ui::spring::FRAME).map(|_| Message::Frame));
        }
        if !self.windows.is_empty() {
            subscriptions.push(iced::time::every(Duration::from_secs(3)).map(|_| Message::RefreshPlaces));
        }
        Subscription::batch(subscriptions)
    }

    fn view(&self) -> Element<'_, Message> {
        widget::text("").into()
    }

    fn view_window(&self, id: window::Id) -> Element<'_, Message> {
        if let Some(props) = self.props.get(&id) {
            return self.props_window(id, props);
        }
        match self.windows.get(&id) {
            Some(win) => self.window(id, win),
            None => widget::text("").into(),
        }
    }

    fn update(&mut self, message: Message) -> T {
        let task = self.handle(message);
        Task::batch([task, self.measure()])
    }
}

impl Files {
    /// An archive picked on its own is measured unpacked, once, off the
    /// UI thread. Checked after every message, so only the cheap way:
    /// the selection's count before anything else.
    fn measure(&mut self) -> T {
        let mut tasks = Vec::new();
        for win in self.windows.values() {
            let tab = win.tab();
            if tab.selected.len() != 1 || tab.in_archive() {
                continue;
            }
            let Some(path) = tab.selected.iter().next() else {
                continue;
            };
            // Not a compressed tar: knowing its size means decompressing it all,
            // which only going in should cost.
            if archive::Format::of(path).is_none_or(archive::Format::read_through) || self.unpacked.contains_key(path) {
                continue;
            }
            self.unpacked.insert(path.clone(), None);
            let path = path.clone();
            tasks.push(
                Task::future(async move {
                    let at = path.clone();
                    let size = tokio::task::spawn_blocking(move || archive::summary(&at, &AtomicBool::new(false)).ok())
                        .await
                        .ok()
                        .flatten();
                    Message::Measured(path, size)
                })
                .map(msg),
            );
        }
        Task::batch(tasks)
    }

    fn handle(&mut self, message: Message) -> T {
        match message {
            Message::Measured(path, size) => {
                self.unpacked.insert(path, size);
                none()
            }
            Message::Nothing | Message::Font => none(),
            Message::Bus(portal::Request::Open(dirs)) => {
                let dirs = if dirs.is_empty() { vec![fs::home()] } else { dirs };
                let mut tasks = Vec::new();
                for d in dirs {
                    // A disk image given opens as its folder once mounted (its
                    // own folder showing, it picked, till then); an archive as
                    // the folder it is.
                    if d.is_file() && mount::Kind::of(&d).is_some_and(mount::Kind::mounts_on_open) {
                        let folder = d.parent().map(Path::to_owned).unwrap_or_else(fs::home);
                        let (id, opened) = self.new_window(Loc::Dir(folder), vec![d.clone()], None);
                        tasks.push(opened);
                        tasks.push(match self.images.get(&d).and_then(|l| l.mounts().into_iter().next()) {
                            Some(place) => self.go(id, Loc::Dir(place), Vec::new()),
                            None => self.mount_image(id, d, false, true, false),
                        });
                    } else {
                        let loc = match archive::Format::of(&d) {
                            Some(_) if d.is_file() => Loc::Archive(d, PathBuf::new()),
                            _ => Loc::Dir(d),
                        };
                        tasks.push(self.open_window(loc, Vec::new(), None));
                    }
                }
                Task::batch(tasks)
            }
            Message::Bus(portal::Request::Show(files)) => {
                let mut by_dir: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
                for file in files {
                    let dir = file.parent().map(Path::to_owned).unwrap_or_else(fs::home);
                    match by_dir.iter_mut().find(|(d, _)| *d == dir) {
                        Some((_, list)) => list.push(file),
                        None => by_dir.push((dir, vec![file])),
                    }
                }
                Task::batch(by_dir.into_iter().map(|(d, f)| self.open_window(Loc::Dir(d), f, None)).collect::<Vec<_>>())
            }
            Message::Bus(portal::Request::Choose(choice)) => {
                let folder = choice
                    .folder
                    .clone()
                    .filter(|f| f.is_dir())
                    .unwrap_or_else(fs::home);
                let name = match &choice.mode {
                    portal::Mode::Save { name } => name.clone(),
                    _ => String::new(),
                };
                let filter = choice.filter;
                self.open_window(Loc::Dir(folder), Vec::new(), Some(Chooser { choice, name, filter }))
            }
            Message::Bus(portal::Request::Withdraw(request)) => {
                let found = self
                    .windows
                    .iter()
                    .find(|(_, w)| w.chooser.as_ref().is_some_and(|c| c.choice.id == request))
                    .map(|(id, _)| *id);
                match found {
                    Some(id) => {
                        if let Some(win) = self.windows.get_mut(&id) {
                            win.chooser = None;
                        }
                        window::close(id)
                    }
                    None => none(),
                }
            }
            Message::Closed(id) => {
                // A Properties window: gone, its counting given up with it.
                if self.props.remove(&id).is_some() {
                    return none();
                }
                if let Some(win) = self.windows.remove(&id) {
                    if let Some(chooser) = win.chooser {
                        portal::answer(chooser.choice.id, portal::Answer::Cancelled);
                    }
                    for tab in win.tabs {
                        if let Some(search) = tab.search {
                            search.stop.store(true, Relaxed);
                        }
                    }
                }
                let mut tasks = vec![self.rewatch()];
                if self.windows.is_empty() {
                    // Kept running for the next window; the pictures can go.
                    self.thumbs.clear();
                    self.asked.clear();
                    // And images mounted for a look, not to keep, are unmounted.
                    for image in std::mem::take(&mut self.passing) {
                        if let Some(lo) = self.images.get(&image).cloned() {
                            tasks.push(
                                Task::future(async move {
                                    let places = lo.mounts();
                                    let result = mount::detach(&lo).await;
                                    Message::Unmounted(window::Id::NONE, lo.image, places, result)
                                })
                                .map(msg),
                            );
                        }
                    }
                }
                Task::batch(tasks)
            }
            Message::Resized(id, size) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    win.size = size;
                }
                self.want_thumbs(id)
            }
            Message::Maximized(id, maximized, square) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    win.maximized = maximized;
                    win.square = square;
                }
                none()
            }
            Message::Focus(id, focused) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    win.focused = focused;
                }
                none()
            }
            Message::Cursor(id, at) => {
                // An edge dragged: the sidebar grows rightward, a column (its
                // handle on its left) leftward.
                if let Some((edge, from, start)) = self.windows.get(&id).and_then(|w| w.resizing) {
                    let moved = at.x - from;
                    match edge {
                        Edge::Sidebar => {
                            self.prefs.sidebar = (start + moved).clamp(150.0, 480.0);
                            let side = self.prefs.sidebar;
                            self.windows.values_mut().for_each(|w| w.side = side);
                        }
                        Edge::Size => self.prefs.size_w = (start - moved).clamp(60.0, 400.0),
                        Edge::Date => self.prefs.date_w = (start - moved).clamp(80.0, 400.0),
                        Edge::Kind => self.prefs.kind_w = (start - moved).clamp(80.0, 500.0),
                    }
                    if let Some(win) = self.windows.get_mut(&id) {
                        win.cursor = at;
                    }
                    return none();
                }
                let band = self.windows.get(&id).filter(|w| w.band.is_some()).map(|w| self.band_point(w, at));
                if let Some(win) = self.windows.get_mut(&id) {
                    win.cursor = at;
                    if let (Some(point), Some(band)) = (band, win.band.as_mut()) {
                        band.1 = point;
                    }
                }
                if band.is_some() {
                    self.select_band(id);
                }
                none()
            }
            Message::Modifiers(mods) => {
                self.modifiers = mods;
                none()
            }
            Message::Key(id, key, mods, captured) => self.key(id, key, mods, captured),
            Message::Released(id) => {
                if self.windows.get_mut(&id).and_then(|w| w.resizing.take()).is_some() {
                    self.prefs.save();
                    return none();
                }
                if let Some(win) = self.windows.get_mut(&id) {
                    win.band = None;
                    let tab = win.tab_mut();
                    if let Some(path) = tab.pending_single.take() {
                        tab.selected = HashSet::from([path]);
                    }
                }
                none()
            }
            Message::Drag(id) => window::drag(id),
            Message::ToggleMaximize(id) => window::toggle_maximize(id),
            Message::Minimize(id) => window::minimize(id, true),
            Message::Close(id) => self.close(id),
            Message::NewTab(id, path) => {
                let loc = path
                    .map(Loc::Dir)
                    .or_else(|| self.windows.get(&id).map(|w| w.tab().loc.clone()))
                    .unwrap_or(Loc::Dir(fs::home()));
                self.new_tab(id, loc)
            }
            Message::PickTab(id, index) => self.pick_tab(id, Some(index)),
            Message::Go(id, loc) => self.go(id, loc, Vec::new()),
            Message::Back(id) => self.step(id, true),
            Message::Forward(id) => self.step(id, false),
            Message::Up(id) => self.up(id),
            Message::Listed(id, tab_id, generation, listed) => {
                let Some(tab) = self
                    .windows
                    .get_mut(&id)
                    .and_then(|w| w.tabs.iter_mut().find(|t| t.id == tab_id))
                else {
                    return none();
                };
                if tab.generation != generation {
                    return none();
                }
                tab.loading = false;
                match listed.as_ref() {
                    Ok(entries) => {
                        tab.entries = entries.clone();
                        tab.error = None;
                    }
                    Err(err) => {
                        tab.entries.clear();
                        tab.error = Some(err.clone());
                    }
                }
                tab.room = tab.loc.dir().and_then(fs::room);
                tab.writable = tab.loc.dir().is_none_or(fs::writable);
                let select = std::mem::take(&mut tab.select_after);
                let rename = tab.rename_after.take();
                self.arrange(id, tab_id);
                let mut tasks = vec![];
                if let Some(win) = self.windows.get_mut(&id)
                    && let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id)
                    && !select.is_empty()
                {
                    tab.selected = select.iter().cloned().collect();
                    tab.focus = select.first().cloned();
                    tab.anchor = tab.focus.clone();
                    tasks.push(self.reveal(id));
                }
                if let Some(path) = rename
                    && let Some(entry) = self
                        .windows
                        .get(&id)
                        .and_then(|w| w.tabs.iter().find(|t| t.id == tab_id))
                        .and_then(|t| t.entries.iter().find(|e| e.path == path))
                        .cloned()
                {
                    tasks.push(self.begin_rename(id, entry.path, entry.name, entry.dir));
                }
                tasks.push(self.want_thumbs(id));
                Task::batch(tasks)
            }
            Message::Changed(path) => {
                let shown = self.windows.values().any(|w| {
                    w.tabs.iter().any(|t| match &t.loc {
                        Loc::Dir(dir) => *dir == path,
                        Loc::Trash => path.ends_with("Trash/files") || path.file_name().is_some_and(|n| n == "files"),
                        Loc::Archive(..) => false,
                    })
                });
                if !shown || !self.reloads.insert(path.clone()) {
                    return none();
                }
                // Gathered: a copy of a thousand files is one reload, not a thousand.
                Task::future(async move {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    Message::Reload(path)
                })
                .map(msg)
            }
            Message::Reload(path) => {
                self.reloads.remove(&path);
                let tabs: Vec<(window::Id, u64)> = self
                    .windows
                    .iter()
                    .flat_map(|(id, w)| {
                        w.tabs
                            .iter()
                            .filter(|t| t.loc.dir() == Some(path.as_path()) || (t.loc == Loc::Trash && path.ends_with("files")))
                            .map(move |t| (*id, t.id))
                    })
                    .collect();
                let mut tasks: Vec<T> = tabs.into_iter().map(|(id, tab)| self.load(id, tab)).collect();
                if path.ends_with("files") {
                    tasks.push(self.refresh_places());
                }
                Task::batch(tasks)
            }
            Message::EditPath(id) => {
                let Some(win) = self.windows.get_mut(&id) else {
                    return none();
                };
                let text = win
                    .tab()
                    .loc
                    .dir()
                    .map(|d| d.to_string_lossy().into_owned())
                    .unwrap_or_default();
                win.tab_mut().path_edit = Some(text);
                let input = win.path_id.clone();
                Task::batch([widget::text_input::focus(input.clone()), widget::text_input::select_all(input)])
            }
            Message::PathInput(id, text) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    win.tab_mut().path_edit = Some(text);
                }
                none()
            }
            Message::PathGo(id) => {
                let Some(text) = self.windows.get_mut(&id).and_then(|w| w.tab_mut().path_edit.take()) else {
                    return none();
                };
                let text = text.trim();
                if text.starts_with("trash:") {
                    return self.go(id, Loc::Trash, Vec::new());
                }
                let path = if let Some(rest) = text.strip_prefix('~') {
                    fs::home().join(rest.trim_start_matches('/'))
                } else {
                    fs::uri_path(text).unwrap_or_else(|| PathBuf::from(text))
                };
                if path.is_dir() {
                    self.go(id, Loc::Dir(path), Vec::new())
                } else if path.exists() {
                    let parent = path.parent().map(Path::to_owned).unwrap_or_default();
                    self.go(id, Loc::Dir(parent), vec![path])
                } else {
                    self.notify(format!("No folder “{text}”"))
                }
            }
            Message::SearchInput(id, query) => {
                let Some(win) = self.windows.get_mut(&id) else {
                    return none();
                };
                let tab = win.tab_mut();
                let tab_id = tab.id;
                if query.is_empty() {
                    if let Some(search) = tab.search.take() {
                        search.stop.store(true, Relaxed);
                    }
                    self.arrange(id, tab_id);
                    return self.want_thumbs(id);
                }
                let lower = query.to_lowercase();
                // At once: what's here that matches.
                let here: Vec<Entry> = tab
                    .entries
                    .iter()
                    .filter(|e| e.name.to_lowercase().contains(&lower))
                    .cloned()
                    .collect();
                let generation = tab.search.as_ref().map_or(0, |s| s.generation) + 1;
                if let Some(old) = tab.search.take() {
                    old.stop.store(true, Relaxed);
                }
                tab.search = Some(Search {
                    query,
                    found: here,
                    running: tab.loc.dir().is_some(),
                    stop: Arc::new(AtomicBool::new(false)),
                    generation,
                });
                tab.selected.clear();
                tab.focus = None;
                tab.scroll = 0.0;
                self.arrange(id, tab_id);
                Task::batch([
                    Task::future(async move {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        Message::RunSearch(id, tab_id, generation)
                    })
                    .map(msg),
                    self.want_thumbs(id),
                ])
            }
            Message::RunSearch(id, tab_id, generation) => {
                let hidden = self.prefs.hidden;
                let Some(tab) = self
                    .windows
                    .get_mut(&id)
                    .and_then(|w| w.tabs.iter_mut().find(|t| t.id == tab_id))
                else {
                    return none();
                };
                let (Some(search), Some(root)) = (tab.search.as_ref(), tab.loc.dir()) else {
                    return none();
                };
                if search.generation != generation {
                    return none();
                }
                let (query, stop, root) = (search.query.clone(), search.stop.clone(), root.to_owned());
                let (tx, rx) = futures::channel::mpsc::unbounded();
                std::thread::spawn(move || {
                    fs::search(&root, &query, hidden, &stop, |batch| tx.unbounded_send(Some(Arc::new(batch))).is_ok());
                    let _ = tx.unbounded_send(None);
                });
                Task::run(rx, move |batch| msg(Message::Found(id, tab_id, generation, batch)))
            }
            Message::Found(id, tab_id, generation, batch) => {
                let Some(tab) = self
                    .windows
                    .get_mut(&id)
                    .and_then(|w| w.tabs.iter_mut().find(|t| t.id == tab_id))
                else {
                    return none();
                };
                let Some(search) = tab.search.as_mut().filter(|s| s.generation == generation) else {
                    return none();
                };
                match batch {
                    Some(batch) => {
                        let known: HashSet<PathBuf> = search.found.iter().map(|e| e.path.clone()).collect();
                        search
                            .found
                            .extend(batch.iter().filter(|e| !known.contains(&e.path)).cloned());
                    }
                    None => search.running = false,
                }
                self.arrange(id, tab_id);
                self.want_thumbs(id)
            }
            Message::SearchSubmit(id) => {
                let Some(win) = self.windows.get_mut(&id) else {
                    return none();
                };
                let tab = win.tab_mut();
                if let Some(first) = tab.entry(0).map(|e| e.path.clone()) {
                    tab.selected = HashSet::from([first.clone()]);
                    tab.focus = Some(first.clone());
                    tab.anchor = Some(first);
                }
                // Out of the field, so the arrows walk the finds.
                widget::text_input::focus(widget::Id::unique())
            }
            Message::Press(id, index) => {
                self.press(id, index);
                none()
            }
            Message::Activate(id, index) => {
                if let Some(win) = self.windows.get_mut(&id)
                    && let Some(path) = win.tab().entry(index).map(|e| e.path.clone())
                {
                    let tab = win.tab_mut();
                    tab.pending_single = None;
                    if !tab.selected.contains(&path) {
                        tab.selected = HashSet::from([path]);
                    }
                }
                self.activate(id)
            }
            Message::RightPress(id, index) => {
                // The list's background hears an item's right press too (a
                // right press isn't kept by the item): the item's came first.
                if index.is_none()
                    && self
                        .windows
                        .get(&id)
                        .is_some_and(|w| self.item_at(w, w.cursor).is_some())
                {
                    return none();
                }
                let Some(win) = self.windows.get_mut(&id) else {
                    return none();
                };
                let at = win.cursor;
                let tab = win.tab_mut();
                let kind = match index.and_then(|i| tab.entry(i).map(|e| e.path.clone())) {
                    Some(path) => {
                        if !tab.selected.contains(&path) {
                            tab.selected = HashSet::from([path.clone()]);
                            tab.anchor = Some(path.clone());
                        }
                        tab.focus = Some(path);
                        MenuKind::Items
                    }
                    None => {
                        tab.selected.clear();
                        MenuKind::Background
                    }
                };
                win.menu = Some(Menu { at, kind, sub: None });
                none()
            }
            Message::MiddlePress(id, index) => {
                let Some((place, chooser)) = self
                    .windows
                    .get(&id)
                    .and_then(|w| Some((w.tab().loc.entered(w.tab().entry(index)?)?, w.chooser.is_some())))
                else {
                    return none();
                };
                // A dialog hands back real files: an archive is one, not a folder.
                if chooser && matches!(place, Loc::Archive(..)) {
                    return none();
                }
                self.new_tab(id, place)
            }
            Message::BandStart(id) => {
                let ctrl = self.modifiers.control();
                let at = self.windows.get(&id).map(|w| self.band_point(w, w.cursor));
                if let (Some(win), Some(at)) = (self.windows.get_mut(&id), at) {
                    win.menu = None;
                    let tab = win.tab_mut();
                    tab.rename = None;
                    tab.path_edit = None;
                    let before = if ctrl { tab.selected.clone() } else { HashSet::new() };
                    tab.selected = before.clone();
                    win.band = Some((at, at, before));
                }
                widget::text_input::focus(widget::Id::unique())
            }
            Message::Scrolled(id, offset) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    win.tab_mut().scroll = offset;
                }
                self.want_thumbs(id)
            }
            Message::DragStarted(id) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    win.tab_mut().pending_single = None;
                    win.band = None;
                    win.dragging = true;
                }
                none()
            }
            Message::DragEnded(id) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    win.end_drag();
                }
                none()
            }
            Message::DragOver(id, target) => {
                let Some(win) = self.windows.get_mut(&id) else {
                    return none();
                };
                // The folder showing has nothing to open.
                let here = win.tab().loc.dir().map(Path::to_path_buf);
                win.spring.over(target.clone().filter(|dir| Some(dir) != here.as_ref()).map(Spot::Dir));
                win.drop_on = target;
                none()
            }
            Message::DragOverTab(id, over) => {
                let Some(win) = self.windows.get_mut(&id) else {
                    return none();
                };
                win.drag_tab = over;
                let active = win.active;
                win.spring.over(over.filter(|index| *index != active).map(Spot::Tab));
                none()
            }
            // Held long enough: the folder or tab opened, to drop into
            // what's in it.
            Message::Frame => {
                let due: Vec<(window::Id, Spot)> = self
                    .windows
                    .iter_mut()
                    .filter_map(|(id, win)| Some((*id, win.spring.due()?)))
                    .collect();
                Task::batch(due.into_iter().map(|(id, spot)| match spot {
                    Spot::Tab(index) => self.pick_tab(id, Some(index)),
                    Spot::Dir(dir) => self.go(id, Loc::Dir(dir), Vec::new()),
                }))
            }
            Message::Dropped(id, target, files, action) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    win.drop_on = None;
                    win.drag_tab = None;
                    win.spring.over(None);
                }
                if !fs::writable(&target) {
                    return self.notify(format!("“{}” is read-only: nothing can be put in it", ops::name(&target)));
                }
                match files {
                    Some(files) => self.drop_files(id, target, files, action),
                    None => none(),
                }
            }
            Message::Menu(id, kind) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    win.menu = if win.menu.as_ref().is_some_and(|m| m.kind == kind) {
                        None
                    } else {
                        Some(Menu { at: win.cursor, kind, sub: None })
                    };
                }
                none()
            }
            Message::CloseMenu(id) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    win.menu = None;
                }
                none()
            }
            Message::Do(id, act) => self.act(id, act),
            Message::RenameInput(id, text) => {
                if let Some(win) = self.windows.get_mut(&id)
                    && let Some((_, name)) = win.tab_mut().rename.as_mut()
                {
                    *name = text;
                }
                none()
            }
            Message::RenameDone(id) => self.finish_rename(id),
            Message::DialogClose(id) => match self.windows.get_mut(&id).and_then(|w| w.dialog.take()) {
                Some(Dialog::Mount(form)) => form.release(),
                _ => none(),
            },
            Message::CompressForm(id, edit) => {
                if let Some(Dialog::Compress(form)) = self.windows.get_mut(&id).and_then(|w| w.dialog.as_mut()) {
                    form.edit(edit);
                }
                none()
            }
            Message::ExtractForm(id, edit) => {
                if let Some(Dialog::Extract(form)) = self.windows.get_mut(&id).and_then(|w| w.dialog.as_mut()) {
                    form.edit(edit);
                }
                none()
            }
            // The explorer's own folder dialog, answering this one.
            Message::ChooseFolder(id) => {
                let start = match self.windows.get(&id).and_then(|w| w.dialog.as_ref()) {
                    Some(Dialog::Compress(form)) => form.save_in.clone(),
                    Some(Dialog::Extract(form)) => form.to.clone(),
                    _ => return none(),
                };
                let (request, answer) = portal::own_request();
                let choice = portal::Choice {
                    id: request,
                    title: "Choose a Folder".into(),
                    mode: portal::Mode::Open { multiple: false, directory: true },
                    accept: Some("Choose".into()),
                    filters: Vec::new(),
                    filter: None,
                    folder: Some(start.clone()),
                };
                let chooser = Chooser { choice, name: String::new(), filter: None };
                Task::batch([
                    self.open_window(Loc::Dir(start), Vec::new(), Some(chooser)),
                    Task::future(async move {
                        match answer.await {
                            Ok(portal::Answer::Chosen { files, .. }) => {
                                files.into_iter().next().map_or(Message::Nothing, |f| Message::FolderChosen(id, f))
                            }
                            _ => Message::Nothing,
                        }
                    })
                    .map(msg),
                ])
            }
            Message::FolderChosen(id, folder) => {
                match self.windows.get_mut(&id).and_then(|w| w.dialog.as_mut()) {
                    Some(Dialog::Compress(form)) => {
                        form.save_in = folder;
                        form.check();
                    }
                    Some(Dialog::Extract(form)) => form.to = folder,
                    _ => {}
                }
                none()
            }
            Message::Counted(id, key, counted) => {
                match self.windows.get_mut(&id).and_then(|w| w.dialog.as_mut()) {
                    Some(Dialog::Compress(form)) if form.items.first() == Some(&key) => form.counted = Some(counted),
                    Some(Dialog::Extract(form)) if form.archive == key => form.counted = Some(counted),
                    _ => {}
                }
                none()
            }
            Message::Clashes(id, op, paths) => {
                if paths.is_empty() {
                    return self.start(id, op);
                }
                if let Some(win) = self.windows.get_mut(&id) {
                    win.dialog = Some(Dialog::Clash { op, paths });
                }
                none()
            }
            Message::ClashAnswer(id, taken) => match self.windows.get_mut(&id).and_then(|w| w.dialog.take()) {
                Some(Dialog::Clash { op, .. }) => self.start(id, with_taken(op, taken)),
                _ => none(),
            },
            Message::Images(loops) => {
                self.images = loops
                    .into_iter()
                    .filter(|l| !l.mounts().is_empty())
                    .map(|l| (l.image.clone(), l))
                    .collect();
                self.passing.retain(|image| self.images.contains_key(image));
                none()
            }
            Message::Mounted { win, image, result, open, keep } => match result {
                Ok(places) => {
                    if !keep {
                        self.passing.insert(image);
                    }
                    let shown = match places.first() {
                        Some(place) if open => self.go(win, Loc::Dir(place.clone()), Vec::new()),
                        _ => none(),
                    };
                    Task::batch([shown, Self::read_images(), self.refresh_places()])
                }
                Err(err) => self.notify(format!("Couldn't mount “{}”: {err}", ops::name(&image))),
            },
            Message::Unmounted(id, image, places, result) => {
                if let Err(err) = result {
                    return Task::batch([self.notify(format!("Couldn't unmount “{}”: {err}", ops::name(&image))), Self::read_images()]);
                }
                self.passing.remove(&image);
                // Tabs inside it go back to where the image is.
                let back = match image.parent() {
                    Some(parent) if image.is_file() => parent.to_owned(),
                    _ => fs::home(),
                };
                let inside: Vec<(window::Id, u64)> = self
                    .windows
                    .iter()
                    .flat_map(|(win, w)| {
                        w.tabs
                            .iter()
                            .filter(|t| t.loc.dir().is_some_and(|d| places.iter().any(|p| d.starts_with(p))))
                            .map(move |t| (*win, t.id))
                    })
                    .collect();
                let mut tasks = vec![Self::read_images(), self.refresh_places()];
                for (win, tab) in inside {
                    if let Some(t) = self.windows.get_mut(&win).and_then(|w| w.tabs.iter_mut().find(|t| t.id == tab)) {
                        t.loc = Loc::Dir(back.clone());
                        t.select_after = vec![image.clone()];
                    }
                    tasks.push(self.load(win, tab));
                }
                if id == window::Id::NONE {
                    return Task::batch(tasks);
                }
                tasks.push(self.notify(format!("Unmounted “{}”", ops::name(&image))));
                Task::batch(tasks)
            }
            Message::Eject(id, image) => self.unmount_image(id, &image),
            Message::EjectDrive(id, place) => Task::future(async move {
                let result = async { mount::eject(&mount::drive(&place).await?).await }.await;
                Message::Unmounted(id, place.clone(), vec![place], result)
            })
            .map(msg),
            Message::Props(id, message) => self.props_msg(id, message),
            Message::Run(id, how) => self.run(id, how),
            Message::ResizeStart(id, edge) => {
                let width = match edge {
                    Edge::Sidebar => self.prefs.sidebar,
                    Edge::Size => self.prefs.size_w,
                    Edge::Date => self.prefs.date_w,
                    Edge::Kind => self.prefs.kind_w,
                };
                if let Some(win) = self.windows.get_mut(&id) {
                    win.resizing = Some((edge, win.cursor.x, width));
                }
                none()
            }
            Message::Probed(id, image, probe) => {
                match self.windows.get_mut(&id).and_then(|w| w.dialog.as_mut()) {
                    Some(Dialog::Mount(form)) if form.image == image => {
                        if let Ok(lo) = &probe {
                            // Checked to start: what one click would mount.
                            let everything = lo.everything();
                            form.checked = lo.volumes.iter().map(|v| everything.contains(&v.number)).collect();
                        }
                        form.probe = Some(probe);
                    }
                    // The dialog went before the look was done: let it go.
                    _ => {
                        if let Ok(lo) = probe {
                            return Task::future(async move {
                                let _ = mount::detach(&lo).await;
                                Message::Nothing
                            })
                            .map(msg);
                        }
                    }
                }
                none()
            }
            Message::MountForm(id, edit) => {
                if let Some(Dialog::Mount(form)) = self.windows.get_mut(&id).and_then(|w| w.dialog.as_mut()) {
                    form.edit(edit);
                }
                none()
            }
            Message::MenuSub(id, sub) => {
                if let Some(menu) = self.windows.get_mut(&id).and_then(|w| w.menu.as_mut()) {
                    menu.sub = sub;
                }
                none()
            }
            Message::DialogConfirm(id) => {
                let Some(win) = self.windows.get_mut(&id) else {
                    return none();
                };
                match win.dialog.take() {
                    Some(Dialog::Delete(paths)) => self.start(id, Op::Delete(paths)),
                    Some(Dialog::EmptyTrash) => self.start(id, Op::EmptyTrash),
                    Some(Dialog::Overwrite(taken)) => {
                        win.dialog = Some(Dialog::Overwrite(taken));
                        self.accept(id)
                    }
                    Some(Dialog::OpenWith(form)) if !form.ready() => {
                        win.dialog = Some(Dialog::OpenWith(form));
                        none()
                    }
                    Some(Dialog::OpenWith(form)) => self.open_as_asked(form),
                    Some(Dialog::Compress(form)) if !form.ready() => {
                        win.dialog = Some(Dialog::Compress(form));
                        none()
                    }
                    Some(Dialog::Compress(form)) => self.start(id, form.op()),
                    Some(Dialog::Extract(form)) if !form.ready() => {
                        win.dialog = Some(Dialog::Extract(form));
                        none()
                    }
                    Some(Dialog::Extract(form)) if form.taken.is_some() => self.start(id, form.op()),
                    // Asked first: what it would land on, found off the UI thread.
                    Some(Dialog::Extract(form)) => {
                        let op = form.op();
                        let (archive, to) = (form.archive.clone(), form.to.clone());
                        let folder = form.in_folder.then(|| form.folder.trim().to_owned());
                        Task::future(async move {
                            let paths = tokio::task::spawn_blocking(move || {
                                archive::clashes(&archive, &to, folder.as_deref(), &AtomicBool::new(false)).unwrap_or_default()
                            })
                            .await
                            .unwrap_or_default();
                            Message::Clashes(id, op, paths)
                        })
                        .map(msg)
                    }
                    Some(Dialog::Mount(form)) if !form.ready() => {
                        win.dialog = Some(Dialog::Mount(form));
                        none()
                    }
                    Some(Dialog::Mount(form)) => {
                        let MountForm { image, probe, checked, writable, open, keep, .. } = form;
                        let Some(Ok(probe)) = probe else {
                            return none();
                        };
                        let numbers: Vec<Option<u32>> =
                            probe.volumes.iter().zip(&checked).filter(|(_, on)| **on).map(|(v, _)| v.number).collect();
                        Task::future(async move {
                            let result = async {
                                // The look was read-only: writable needs the image set up again.
                                let lo = if writable {
                                    mount::detach(&probe).await?;
                                    mount::attach(&image, true).await?
                                } else {
                                    probe
                                };
                                mount::mount(&lo, &numbers).await
                            }
                            .await;
                            Message::Mounted { win: id, image, result, open, keep }
                        })
                        .map(msg)
                    }
                    Some(Dialog::Run(path)) => {
                        win.dialog = Some(Dialog::Run(path));
                        self.run(id, RunHow::Run)
                    }
                    // Enter on the question: keep both, the gentlest.
                    Some(Dialog::Clash { op, .. }) => self.start(id, with_taken(op, archive::Taken::KeepBoth)),
                    Some(Dialog::Errors(_)) | None => none(),
                }
            }
            Message::OpenForm(id, edit) => {
                if let Some(Dialog::OpenWith(form)) = self.windows.get_mut(&id).and_then(|w| w.dialog.as_mut()) {
                    form.edit(edit);
                }
                none()
            }
            Message::OpenWithNow(id, app) => {
                if let Some(Dialog::OpenWith(form)) = self.windows.get_mut(&id).and_then(|w| w.dialog.as_mut()) {
                    form.edit(OpenEdit::Pick(app));
                }
                self.handle(Message::DialogConfirm(id))
            }
            Message::Op(job, OpEvent::Progress(progress)) => {
                if let Some(job) = self.jobs.iter_mut().find(|j| j.id == job) {
                    job.progress = progress;
                }
                none()
            }
            Message::Op(job, OpEvent::Done(outcome)) => {
                let Some(at) = self.jobs.iter().position(|j| j.id == job) else {
                    return none();
                };
                let job = self.jobs.remove(at);
                let mut tasks = vec![self.refresh_places()];
                if !outcome.errors.is_empty()
                    && let Some(win) = self.windows.get_mut(&job.win)
                {
                    win.dialog = Some(Dialog::Errors(outcome.errors.clone()));
                }
                if let Some(undo) = outcome.undo.clone() {
                    let done = match &job.op {
                        Op::Trash(list) => format!("Moved {} to the Trash", count(list.len())),
                        Op::Copy(list, _) => format!("Copied {}", count(list.len())),
                        Op::Move(list, _) => format!("Moved {}", count(list.len())),
                        Op::Unpack { archive, .. } => format!("Extracted “{}”", ops::name(archive)),
                        _ => String::new(),
                    };
                    self.undo = Some(undo);
                    if !done.is_empty() {
                        tasks.push(self.notify(done));
                    }
                } else if matches!(job.op, Op::Restore(_) | Op::Return(_)) && outcome.errors.is_empty() {
                    tasks.push(self.notify(format!("Put back {}", count(outcome.made.len()))));
                } else if !outcome.made.is_empty() {
                    match &job.op {
                        Op::Extract { open: true, .. } => {
                            // Anything that could run code goes to an app picked for it.
                            let (risky, plain): (Vec<PathBuf>, Vec<PathBuf>) =
                                outcome.made.iter().cloned().partition(|p| mime::runs_code(mime::detect(p)));
                            if !plain.is_empty() {
                                tasks.push(self.open_files(job.win, plain));
                            }
                            if !risky.is_empty() {
                                tasks.push(self.open_with(job.win, risky));
                            }
                        }
                        Op::Extract { to, .. } => {
                            tasks.push(self.notify(format!("Extracted {} into “{}”", count(outcome.made.len()), ops::name(to))));
                        }
                        Op::Compress { to, .. } => tasks.push(self.notify(format!("Made “{}”", ops::name(to)))),
                        Op::Unpack { archive, .. } => tasks.push(self.notify(format!("Extracted “{}”", ops::name(archive)))),
                        _ => {}
                    }
                }
                // What a paste made, picked where it landed.
                let made_in = outcome.made.first().and_then(|m| m.parent().map(Path::to_owned));
                if let Some(dir) = made_in
                    && let Some(win) = self.windows.get_mut(&job.win)
                    && win.tab().loc.dir() == Some(dir.as_path())
                {
                    win.tab_mut().select_after = outcome.made.clone();
                }
                // Every folder it touched, read again now (the watcher may
                // be late, or not see a disk at all).
                let mut touched: HashSet<PathBuf> = outcome
                    .made
                    .iter()
                    .filter_map(|m| m.parent().map(Path::to_owned))
                    .collect();
                let trash = match &job.op {
                    Op::Copy(list, to) | Op::Move(list, to) => {
                        touched.insert(to.clone());
                        touched.extend(list.iter().filter_map(|p| p.parent().map(Path::to_owned)));
                        false
                    }
                    Op::Trash(list) | Op::Delete(list) => {
                        touched.extend(list.iter().filter_map(|p| p.parent().map(Path::to_owned)));
                        true
                    }
                    Op::Return(pairs) => {
                        touched.extend(pairs.iter().filter_map(|(_, to)| to.parent().map(Path::to_owned)));
                        true
                    }
                    Op::Restore(_) | Op::EmptyTrash => true,
                    // What they made is all they touched (its folder is read again above).
                    Op::Compress { .. } | Op::Extract { .. } | Op::Unpack { .. } => false,
                };
                let tabs: Vec<(window::Id, u64)> = self
                    .windows
                    .iter()
                    .flat_map(|(id, w)| {
                        w.tabs
                            .iter()
                            .filter(|t| match &t.loc {
                                Loc::Dir(dir) => touched.contains(dir),
                                Loc::Trash => trash,
                                Loc::Archive(..) => false,
                            })
                            .map(move |t| (*id, t.id))
                    })
                    .collect();
                tasks.extend(tabs.into_iter().map(|(id, tab)| self.load(id, tab)));
                // Unpacked into a new folder, and asked to show it: there.
                if let Op::Unpack { show: true, .. } = &job.op
                    && outcome.errors.is_empty()
                    && let [folder] = outcome.made.as_slice()
                    && folder.is_dir()
                {
                    tasks.push(self.go(job.win, Loc::Dir(folder.clone()), Vec::new()));
                }
                Task::batch(tasks)
            }
            Message::StopJob(job) => {
                if let Some(job) = self.jobs.iter().find(|j| j.id == job) {
                    job.stop.store(true, Relaxed);
                }
                none()
            }
            Message::Thumb(path, picture) => {
                if let Some(picture) = picture {
                    self.thumbs.insert(
                        path,
                        widget::image::Handle::from_rgba(picture.width, picture.height, picture.rgba.clone()),
                    );
                }
                none()
            }
            Message::Paste(id, files) => {
                let (Some(files), Some(here)) = (files, self.here(id)) else {
                    return none();
                };
                if files.cut {
                    let sources: Vec<PathBuf> = files.paths.into_iter().filter(|p| p.parent() != Some(here.as_path())).collect();
                    if sources.is_empty() {
                        return none();
                    }
                    self.start(id, Op::Move(sources, here))
                } else {
                    self.start(id, Op::Copy(files.paths, here))
                }
            }
            Message::NameInput(id, name) => {
                if let Some(chooser) = self.windows.get_mut(&id).and_then(|w| w.chooser.as_mut()) {
                    chooser.name = name;
                }
                none()
            }
            Message::Accept(id) => {
                let picked_dir = self.windows.get(&id).and_then(|w| match w.tab().selection().as_slice() {
                    [one] if one.dir => Some(one.path.clone()),
                    _ => None,
                });
                let open_mode = self
                    .windows
                    .get(&id)
                    .and_then(|w| w.chooser.as_ref())
                    .is_some_and(|c| matches!(c.choice.mode, portal::Mode::Open { directory: false, .. }));
                match picked_dir {
                    // A folder picked in Open: in, not chosen.
                    Some(dir) if open_mode => self.go(id, Loc::Dir(dir), Vec::new()),
                    _ => self.accept(id),
                }
            }
            Message::PickFilter(id, index) => {
                let Some(win) = self.windows.get_mut(&id) else {
                    return none();
                };
                win.menu = None;
                if let Some(chooser) = win.chooser.as_mut() {
                    chooser.filter = Some(index);
                }
                let tab_id = win.tab().id;
                self.arrange(id, tab_id);
                self.want_thumbs(id)
            }
            Message::RefreshPlaces => {
                for win in self.windows.values_mut() {
                    for tab in &mut win.tabs {
                        tab.room = tab.loc.dir().and_then(fs::room);
                        tab.writable = tab.loc.dir().is_none_or(fs::writable);
                    }
                }
                self.refresh_places()
            }
            Message::Places(read) => {
                let (bookmarks, drives, full) = read.as_ref().clone();
                // GTK's list starts with the user's folders, listed above already.
                self.bookmarks = bookmarks
                    .into_iter()
                    .filter(|b| !self.places.iter().any(|p| p.path == b.path))
                    .collect();
                self.drives = drives;
                self.trash_full = full;
                none()
            }
            Message::NoticeGone(serial) => {
                if self.notice.as_ref().is_some_and(|(_, s)| *s == serial) {
                    self.notice = None;
                }
                none()
            }
        }
    }
}

pub fn count(n: usize) -> String {
    if n == 1 {
        "1 item".to_owned()
    } else {
        format!("{n} items")
    }
}

/// Runs the explorer: windows on `open` (none if started by the bus).
pub fn run(start: Start) -> iced::Result {
    cosmic::app::run::<Files>(
        app::Settings::default()
            .no_main_window(true)
            .exit_on_close(false),
        start,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic::iced::clipboard::mime::AsMimeTypes;

    #[test]
    fn file_lists_round_trip_the_clipboard() {
        let list = FileList {
            paths: vec![PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/c")],
            cut: true,
        };
        let gnome = list.as_bytes(GNOME_FILES).unwrap().into_owned();
        assert_eq!(String::from_utf8_lossy(&gnome), "cut\nfile:///tmp/a%20b\nfile:///tmp/c");
        let back = FileList::try_from((gnome, GNOME_FILES.to_owned())).unwrap();
        assert_eq!((back.paths, back.cut), (list.paths.clone(), true));
        let uris = list.as_bytes(URI_LIST).unwrap().into_owned();
        let back = FileList::try_from((uris, URI_LIST.to_owned())).unwrap();
        assert_eq!((back.paths, back.cut), (list.paths, false));
        assert!(FileList::try_from((b"# nothing\n".to_vec(), URI_LIST.to_owned())).is_err());
    }
}
