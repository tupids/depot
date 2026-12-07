//! Taking work that is not committed along when the clone changes what it shows.

use std::path::Path;

use anyhow::{Context, Result, bail};
use gix::ObjectId;
use gix::objs::{Kind, Write as _};

use crate::journal::Journal;
use crate::layout::{hides_inside, mono_path, shown_path};
use crate::push::merge;
use crate::repo::{Repo, delete_ref, parse_id, set_ref, step, worktree};

/// The changes to tracked files that are not committed, as a commit in the layout of the
/// monorepo on top of the monorepo commit they were made on. It also holds the changes that
/// the current project does not show.
const WORK: &str = "work";

/// Folder in the git directory for untracked files, under their paths in the monorepo.
pub const PARKED: &str = "ws-parked";

pub fn shown_tree(repo: &Repo, head: ObjectId) -> Result<ObjectId> {
    let stand_in = repo.stand_in(head)?;

    repo.tree_of(stand_in.unwrap_or(head))
}

/// The commit with the changes that were saved at an earlier switch and that no layout has
/// shown since.
pub fn saved_work(repo: &Repo) -> Result<Option<ObjectId>> {
    repo.find_ref(&repo.private_ref(WORK))
}

/// Saves the changes to tracked files that are not committed. `stash` is what
/// `git stash create` printed for them, `head` is the commit that is checked out in the layout
/// of `project`, and `head_mono` is the monorepo commit for it.
pub fn save_work(
    repo: &mut Repo,
    stash: &str,
    project: Option<&str>,
    head: ObjectId,
    head_mono: ObjectId,
) -> Result<()> {
    let shown = shown_tree(repo, head)?;
    let work = if stash.is_empty() {
        shown
    } else {
        repo.tree_of(parse_id(stash)?)?
    };

    let prior = repo.find_ref(&repo.private_ref(WORK))?;

    // The files outside the workspace come from the changes saved at an earlier switch, moved onto
    // the commits that were made or pulled since.
    let rest = match prior {
        None => head_mono,
        Some(prior) => {
            let below = repo.parents_of(prior)?.first().copied();

            if below == Some(head_mono) {
                prior
            } else {
                let (tree, conflict) = merge(repo, below, [head_mono, prior], None)?;

                if let Some(name) = conflict {
                    bail!(
                        "the uncommitted changes to {name}, made in another project, do not fit the commits that came since. They are kept in {}",
                        repo.private_ref(WORK)
                    );
                }

                tree
            }
        }
    };

    let tree = match project {
        Some(project) => repo
            .mono_tree(work, rest, project)?
            .context("the checkout is empty")?,
        None if work == shown => repo.tree_of(rest)?,
        None => work,
    };

    if tree == repo.tree_of(head_mono)? {
        if prior.is_some() {
            repo.update_refs(vec![delete_ref(&repo.private_ref(WORK))?])?;
        }

        return Ok(());
    }

    let who = "git ws <git-ws@localhost> 0 +0000";
    let commit = format!(
        "tree {tree}\nparent {head_mono}\nauthor {who}\ncommitter {who}\n\nuncommitted changes\n"
    );

    let id = repo
        .git
        .objects
        .write_buf(Kind::Commit, commit.as_bytes())?;

    repo.update_refs(vec![set_ref(&repo.private_ref(WORK), id, None)?])
}

/// Puts the saved changes back into the files that `project` shows. `head` is the monorepo
/// commit that is checked out.
pub fn apply_work(repo: &mut Repo, top: &str, project: Option<&str>, head: ObjectId) -> Result<()> {
    let Some(work) = repo.find_ref(&repo.private_ref(WORK))? else {
        return Ok(());
    };

    let shown = shown_tree(repo, head)?;
    let tree = repo.tree_of(work)?;
    let target = match project {
        Some(project) => repo
            .workspace_tree(work, project)?
            .context("the uncommitted changes remove the project")?,
        None => tree,
    };

    worktree(
        top,
        &[
            "read-tree",
            "-m",
            "-u",
            &shown.to_string(),
            &target.to_string(),
        ],
    )?;

    // shortcut: every change comes back unstaged, and a file that was added comes back
    // untracked. Upgrade by saving the index too if staged work matters across a switch.
    worktree(top, &["reset", "-q"])?;

    let hidden = match project {
        Some(project) => repo.mono_tree(target, head, project)? != Some(tree),
        None => false,
    };

    if !hidden {
        repo.update_refs(vec![delete_ref(&repo.private_ref(WORK))?])?;
    }

    Ok(())
}

/// Moves the untracked and ignored files of the checkout into the git directory, under their
/// paths in the monorepo. A checkout of another layout would leave them in the wrong place.
pub fn park(
    repo: &Repo,
    top: &str,
    project: Option<&str>,
    mappings: &[(String, String)],
    journal: &mut Journal,
) -> Result<()> {
    let listing = worktree(top, &["status", "--porcelain", "-z", "--ignored"])?;

    let mut set_aside = |shown: &str| -> Result<()> {
        let from = Path::new(top).join(shown);
        let to = Path::new(&repo.dir)
            .join(PARKED)
            .join(mono_path(project, mappings, shown));

        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)?;
        }

        journal
            .rename(&from, &to)
            .with_context(|| format!("cannot set {shown} aside as {}", to.display()))
    };

    for entry in listing.split('\0') {
        let untracked = entry
            .strip_prefix("?? ")
            .or_else(|| entry.strip_prefix("!! "));

        // Git lists a folder without tracked files as one entry that ends in a slash.
        let Some(shown) = untracked.map(|shown| shown.trim_end_matches('/')) else {
            continue;
        };

        set_aside(shown)?;
    }

    // Git does not list a folder that holds no file. The search runs after the loop above, which
    // has moved the large ignored folders away.
    let mut empty = Vec::new();

    empty_folders(Path::new(top), "", &mut empty)?;

    for shown in empty {
        set_aside(&shown)?;
    }

    Ok(())
}

/// Collects the folders in `folder` that hold no file, as paths from `top`. Of folders inside
/// each other only the outermost is collected. True if `folder` itself holds no file.
fn empty_folders(top: &Path, folder: &str, found: &mut Vec<String>) -> Result<bool> {
    let start = found.len();
    let mut empty = true;

    for entry in std::fs::read_dir(top.join(folder))? {
        let entry = entry?;
        let name = entry.file_name();
        let is_folder = entry.file_type()?.is_dir();

        // A `.git` is the workspace's own git directory, or the one of a repo inside the workspace.
        let Some(name) = name.to_str().filter(|name| is_folder && *name != ".git") else {
            empty = false;

            continue;
        };

        let path = if folder.is_empty() {
            name.to_string()
        } else {
            format!("{folder}/{name}")
        };

        if empty_folders(top, &path, found)? {
            found.push(path);
        } else {
            empty = false;
        }
    }

    if empty {
        found.truncate(start);
    }

    Ok(empty)
}

/// Moves the files that `park` set aside back to where `project` shows them. A file that the
/// project does not show stays in the git directory for a later layout.
pub fn restore(
    repo: &Repo,
    top: &str,
    project: Option<&str>,
    mappings: &[(String, String)],
    journal: &mut Journal,
) -> Result<()> {
    let parked = Path::new(&repo.dir).join(PARKED);

    if parked.is_dir() {
        unpark(&parked, Path::new(top), project, mappings, "", journal)?;
    }

    Ok(())
}

fn unpark(
    parked: &Path,
    top: &Path,
    project: Option<&str>,
    mappings: &[(String, String)],
    folder: &str,
    journal: &mut Journal,
) -> Result<()> {
    for entry in std::fs::read_dir(parked.join(folder))? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().context("a file name is not UTF-8")?;
        let mono = if folder.is_empty() {
            name.to_string()
        } else {
            format!("{folder}/{name}")
        };

        let is_folder = entry.file_type()?.is_dir();

        let Some(shown) = shown_path(project, mappings, &mono, is_folder) else {
            // A folder that is not shown can hold one that is, as `projects` holds
            // `projects/a`.
            let inside = format!("{mono}/");
            let mut roots = project
                .into_iter()
                .chain(mappings.iter().map(|(_, value)| value.as_str()));

            if is_folder && roots.any(|root| root.starts_with(&inside)) {
                unpark(parked, top, project, mappings, &mono, journal)?;
            }

            continue;
        };

        let to = top.join(&shown);

        // A folder with something inside that the layout leaves out goes back piece by piece.
        let split =
            is_folder && project.is_some_and(|project| hides_inside(project, mappings, &mono));

        if split {
            std::fs::create_dir_all(&to)?;
        }

        if !shown.is_empty() && !split && to.symlink_metadata().is_err() {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }

            journal.rename(&entry.path(), &to)?;
        } else if is_folder && to.is_dir() {
            unpark(parked, top, project, mappings, &mono, journal)?;
        } else {
            step(&format!(
                "{mono} stays in .git/{PARKED}, because {shown} is in the way"
            ));
        }
    }

    // Only an emptied folder is removed. One with files left in it stays.
    std::fs::remove_dir(parked.join(folder)).ok();

    Ok(())
}
