//! What puts a `git ws switch` back as it was, also after the program was killed.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use gix::ObjectId;

use crate::layout::stored;
use crate::push::CARRIED;
use crate::repo::{LAYOUT, Repo, common_dir, git_dir, ref_changes, step, top_dir, worktree};
use crate::worktrees::write_stand_ins;

/// A folder in the git directory. It is there from just before a switch changes the clone until
/// the switch is complete or undone, so a later command only finds it after a kill. Its files:
/// `refs`, `path`, `local`, STASH, MARKED and copies of the files in KEPT hold what the clone was
/// like, and the two logs below hold every move of a file.
const JOURNAL: &str = "ws-switch";

/// The journal while it is written or removed. A kill then never leaves half of one under
/// JOURNAL.
const SCRATCH: &str = "ws-switch.new";

/// The log of the moves made before the checked out files change.
const PARKED_LOG: &str = "parked";

/// The log of the moves made after that. The file is created just before the checked out files
/// change, so `undo` checks the old files out again if it is there.
const RESTORED_LOG: &str = "restored";

/// The file of the journal with the commit that `git stash create` made of the changed files.
pub const STASH: &str = "stash";

/// The file of the journal with the files that were only marked to be added, as `git add -N`
/// marks them. Each name ends in a NUL.
pub const MARKED: &str = "marked";

/// The files in the git directory that a switch writes again.
const KEPT: [&str; 1] = [LAYOUT];

/// The refs that a switch changes. The stand-ins of the worktree come on top.
const SWITCHED: [&str; 5] = [
    "refs/heads/",
    "refs/namespaces/ws/",
    "refs/remotes/origin/",
    "refs/ws/",
    CARRIED,
];

// shortcut: the list is held in memory and written into the journal, about 100 bytes for each
// stand-in. Upgrade by keeping a copy of the packed-refs file if that gets too large.
pub fn switched_refs(repo: &Repo) -> Result<HashMap<String, ObjectId>> {
    let mut found = HashMap::new();

    for prefix in SWITCHED {
        found.extend(repo.refs(prefix)?);
    }

    // The main worktree keeps it under refs/ws/ above.
    if !repo.is_main() {
        found.extend(repo.refs(&repo.private_ref("work"))?);
    }

    // With more than one worktree these are refs of each worktree, which worktrees.rs writes.
    for (commit, stand_in) in repo.stand_ins()? {
        found.insert(format!("refs/replace/{commit}"), stand_in);
    }

    Ok(found)
}

/// Writes a file of the journal and waits until it is on the disk.
fn write_synced(path: &Path, bytes: &[u8]) -> Result<File> {
    let mut file = File::create(path)?;

    file.write_all(bytes)?;
    file.sync_all()?;

    Ok(file)
}

/// Waits until the names in `folder` are on the disk. A file that was synced can still lose its
/// name in a power cut.
fn sync_folder(folder: &Path) -> Result<()> {
    File::open(folder)?.sync_all()?;

    Ok(())
}

pub struct Journal {
    dir: PathBuf,
    log: File,
}

impl Journal {
    /// Writes down what the clone is like now: its refs, the project it shows, and its layout
    /// file.
    pub fn start(
        repo: &Repo,
        refs: &HashMap<String, ObjectId>,
        path: Option<&str>,
    ) -> Result<Self> {
        let scratch = Path::new(&repo.dir).join(SCRATCH);
        let dir = Path::new(&repo.dir).join(JOURNAL);
        let listing: String = refs
            .iter()
            .map(|(name, id)| format!("{id} {name}\n"))
            .collect();

        std::fs::remove_dir_all(&scratch).ok();
        std::fs::create_dir(&scratch)?;
        write_synced(&scratch.join("refs"), listing.as_bytes())?;
        write_synced(&scratch.join("path"), stored(path).as_bytes())?;
        write_synced(
            &scratch.join("local"),
            repo.local_only().to_string().as_bytes(),
        )?;

        for name in KEPT {
            if let Ok(text) = std::fs::read(Path::new(&repo.dir).join(name)) {
                write_synced(&scratch.join(name), &text)?;
            }
        }

        let log = write_synced(&scratch.join(PARKED_LOG), b"")?;

        sync_folder(&scratch)?;
        std::fs::rename(&scratch, &dir)?;
        sync_folder(Path::new(&repo.dir))?;

        Ok(Self { dir, log })
    }

    /// Moves a file or folder. The move is in the log, and the log on the disk, before it
    /// happens. So `undo` can take it back after a kill or a power cut at any moment.
    pub fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        let mut record = Vec::new();

        for path in [from, to] {
            record.extend_from_slice(path.as_os_str().as_bytes());
            record.push(0);
        }

        self.log.write_all(&record)?;
        self.log.sync_data()?;
        std::fs::rename(from, to)?;

        Ok(())
    }

    /// Adds the file `name` to the journal.
    pub fn note(&self, name: &str, text: &str) -> Result<()> {
        write_synced(&self.dir.join(name), text.as_bytes())?;

        sync_folder(&self.dir)
    }

    /// Has to be called before the checked out files change.
    pub fn files_change(&mut self) -> Result<()> {
        self.log = write_synced(&self.dir.join(RESTORED_LOG), b"")?;

        sync_folder(&self.dir)
    }
}

/// Removes the journal: the switch it belongs to is complete, or undone.
pub fn end(repo: &Repo) -> Result<()> {
    let scratch = Path::new(&repo.dir).join(SCRATCH);

    std::fs::remove_dir_all(&scratch).ok();
    std::fs::rename(Path::new(&repo.dir).join(JOURNAL), &scratch)?;
    std::fs::remove_dir_all(&scratch)?;

    Ok(())
}

/// Takes back the moves in `log`, the last one first. A move that never happened, or that was
/// taken back before, is skipped.
fn take_back(log: &Path) -> Result<()> {
    let Ok(bytes) = std::fs::read(log) else {
        return Ok(());
    };

    let mut paths: Vec<&[u8]> = bytes.split(|byte| *byte == 0).collect();

    // The part after the last NUL is empty, or the start of a record that a kill cut off.
    paths.pop();

    for [from, to] in paths.as_chunks::<2>().0.iter().rev() {
        let from = Path::new(OsStr::from_bytes(from));
        let to = Path::new(OsStr::from_bytes(to));

        if to.symlink_metadata().is_err() {
            continue;
        }

        if from.symlink_metadata().is_ok() {
            step(&format!(
                "{} stays where it is, because {} is in the way",
                to.display(),
                from.display()
            ));

            continue;
        }

        if let Some(folder) = from.parent() {
            std::fs::create_dir_all(folder)?;
        }

        std::fs::rename(to, from)?;

        // The folders that the move emptied go too, such as .git/ws-parked.
        let mut emptied = to.parent();

        while let Some(folder) = emptied
            && std::fs::remove_dir(folder).is_ok()
        {
            emptied = folder.parent();
        }
    }

    Ok(())
}

/// Puts the clone back as the journal says it was. It can run again after a kill of its own.
pub fn undo(repo: &mut Repo, top: &str) -> Result<()> {
    let dir = Path::new(&repo.dir).join(JOURNAL);
    let listing = std::fs::read_to_string(dir.join("refs"))?;
    let path = std::fs::read_to_string(dir.join("path"))?;
    let local = std::fs::read_to_string(dir.join("local"))?;
    let stash = std::fs::read_to_string(dir.join(STASH)).unwrap_or_default();
    let marked = std::fs::read_to_string(dir.join(MARKED)).unwrap_or_default();
    let mut refs = HashMap::new();

    for line in listing.lines() {
        let (id, name) = line
            .split_once(' ')
            .context("the journal of the checkout is damaged")?;

        refs.insert(name.to_string(), ObjectId::from_hex(id.as_bytes())?);
    }

    // The untracked files leave the folder before the old files are checked out, which would
    // overwrite one that is in their way.
    take_back(&dir.join(RESTORED_LOG))?;

    let (stand_ins, edits): (Vec<_>, Vec<_>) = ref_changes(&switched_refs(repo)?, &refs)?
        .into_iter()
        .partition(|edit| edit.name.as_bstr().starts_with(b"refs/replace/"));

    write_stand_ins(repo, stand_ins)?;

    if !edits.is_empty() {
        repo.update_packed_refs(edits)?;
    }

    repo.set_view(&path, local == "true")?;

    for name in KEPT {
        let file = Path::new(&repo.dir).join(name);

        match std::fs::read(dir.join(name)) {
            Ok(text) => std::fs::write(&file, text)?,
            Err(_) => drop(std::fs::remove_file(&file)),
        }
    }

    // shortcut: if git was stopped while it wrote the files of the new layout, the ones it had
    // written stay behind as untracked files. Upgrade by removing the files that are in the new
    // tree and not in the old one.
    if dir.join(RESTORED_LOG).exists() {
        worktree(top, &["reset", "-q", "--hard"])?;

        // The stash also holds what was staged.
        if !stash.is_empty() {
            worktree(top, &["stash", "apply", "-q", "--index", &stash])?;
        }
    }

    take_back(&dir.join(PARKED_LOG))?;

    let mut mark = vec!["add", "-N", "--"];

    mark.extend(
        marked
            .split('\0')
            .filter(|path| !path.is_empty() && Path::new(top).join(path).exists()),
    );

    if mark.len() > 3 {
        worktree(top, &mark)?;
    }

    Ok(())
}

/// Keeps other `git ws` commands out of this clone until the returned file is dropped.
pub fn lock() -> Result<File> {
    // The lock is on the git directory itself, so no file is left behind. The system drops the
    // lock of a program that ends, also of one that was killed.
    let lock = File::open(common_dir()?)?;

    lock.try_lock()
        .ok()
        .context("another `git ws` command is running here")?;

    Ok(lock)
}

/// `git ws repair`: puts a clone back that a killed switch left half changed.
pub fn repair() -> Result<()> {
    let dir = git_dir()?;

    if !Path::new(&dir).join(JOURNAL).exists() {
        step("nothing to repair");

        return Ok(());
    }

    let mut repo = Repo::new(&dir)?;

    undo(&mut repo, &top_dir()?)?;
    end(&repo)?;
    step("the checkout is undone");

    Ok(())
}

/// True in a clone that a killed switch left half changed, or while a switch runs.
pub fn half_switched(dir: &str) -> bool {
    Path::new(dir).join(JOURNAL).exists()
}

/// Fails in a clone that a killed switch left half changed. Any command there would read
/// commits and files in the wrong layout.
pub fn refuse_half_switched(dir: &str) -> Result<()> {
    if half_switched(dir) {
        bail!("a `git ws switch` did not finish here. Run `git ws repair`");
    }

    Ok(())
}
