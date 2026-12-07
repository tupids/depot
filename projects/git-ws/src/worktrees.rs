//! The worktrees of a workspace, each with a view of its own.
//!
//! Git reads the stand-ins from refs/replace/, which all worktrees share. A clone with one
//! worktree keeps each stand-in there, packed. Once it has more, refs/replace/<commit> is a
//! symbolic ref to refs/worktree/ws/replace/<commit>, a ref that git keeps for each worktree on its
//! own, so each worktree reads the stand-ins of its own view. Git fails with "bad object" on a
//! replace ref that leads nowhere, so every worktree has that ref for every commit that any view
//! replaces. In a view without a stand-in for the commit, it is a symbolic ref to
//! refs/ws/copy/<commit>: a copy of the commit with one more newline at the end of its message,
//! which `git log` does not show. Git refuses to replace a commit with itself.
//!
//! Git never packs a symbolic ref or a ref of one worktree, so each of these is a file that every
//! git command reads. A clone goes back to packed stand-ins once it has one worktree again.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context, Result};
use gix::ObjectId;
use gix::objs::{Kind, Write};
use gix::refs::Target;
use gix::refs::transaction::{Change, RefEdit};

use crate::fetch::stand_in;
use crate::repo::{
    LAYOUT, Repo, TARGETS, VIEW_LOCAL, VIEW_PATH, delete_ref, parse_id, set_ref, symbolic_ref,
};

const REPLACE: &str = "refs/replace/";
const COPIES: &str = "refs/ws/copy/";

/// Another worktree of the clone.
struct Other {
    /// What names a ref of that worktree alone from here, such as `worktrees/<id>/`.
    prefix: String,

    /// Its git directory.
    dir: String,
}

fn absolute(path: &Path) -> Result<String> {
    Ok(std::path::absolute(path)?
        .to_str()
        .context("the path of a worktree is not UTF-8")?
        .to_string())
}

/// Every worktree of the clone but the one of `repo`.
fn others(repo: &Repo) -> Result<Vec<Other>> {
    let mut found = Vec::new();

    if !repo.is_main() {
        found.push(Other {
            prefix: "main-worktree/".to_string(),
            dir: repo.common.clone(),
        });
    }

    // Git and gitoxide can spell the same folder in different ways.
    let mine = std::fs::canonicalize(&repo.dir)?;

    for proxy in repo.git.worktrees()? {
        let dir = absolute(proxy.git_dir())?;

        if std::fs::canonicalize(&dir)? != mine {
            found.push(Other {
                prefix: format!("worktrees/{}/", proxy.id()?),
                dir,
            });
        }
    }

    Ok(found)
}

/// The git directories of all worktrees of the clone, the one of `repo` first.
pub fn dirs(repo: &Repo) -> Result<Vec<String>> {
    let mut found = vec![repo.dir.clone()];

    found.extend(others(repo)?.into_iter().map(|other| other.dir));

    Ok(found)
}

/// True if the clone has a linked worktree next to the main one.
pub fn linked(repo: &Repo) -> Result<bool> {
    Ok(!repo.git.worktrees()?.is_empty())
}

/// The ref of the copy of `commit`. The copy is made if it is missing, and the edit that keeps it
/// goes into `made`.
fn copy_of(repo: &Repo, commit: ObjectId, made: &mut Vec<RefEdit>) -> Result<String> {
    let name = format!("{COPIES}{commit}");
    let listed = made.iter().any(|edit| edit.name.as_bstr() == name.as_str());

    if !listed && repo.find_ref(&name)?.is_none() {
        let mut data = repo.git.find_object(commit)?.data.clone();

        data.push(b'\n');

        let copy = repo.git.objects.write_buf(Kind::Commit, &data)?;

        made.push(set_ref(&name, copy, None)?);
    }

    Ok(name)
}

/// The edit that points the ref `name` of a worktree at `stand_in`, or at the copy of `commit`
/// for a view without a stand-in.
fn target(
    repo: &Repo,
    name: &str,
    commit: ObjectId,
    stand_in: Option<ObjectId>,
    copies: &mut Vec<RefEdit>,
) -> Result<RefEdit> {
    match stand_in {
        Some(stand_in) => set_ref(name, stand_in, None),
        None => symbolic_ref(name, &copy_of(repo, commit, copies)?),
    }
}

/// The stand-in of `commit` in the view of the worktree that `viewer` opens.
fn stand_in_for(viewer: &Repo, commit: ObjectId) -> Result<Option<ObjectId>> {
    let Some(path) = viewer.workspace_path() else {
        return Ok(None);
    };

    // A commit at the cut of a shallow clone has no parents here, as in the walks of fetch.rs.
    let parents: Vec<ObjectId> = viewer
        .parents_of(commit)?
        .into_iter()
        .filter(|parent| viewer.git.has_object(parent))
        .collect();

    Ok(match stand_in(viewer, commit, &parents, &path)? {
        Some(RefEdit {
            change:
                Change::Update {
                    new: Target::Object(id),
                    ..
                },
            ..
        }) => Some(id),
        _ => None,
    })
}

/// The commit that `edit` sets the stand-in for, and the stand-in. None for a removal.
fn replaced(edit: &RefEdit) -> Result<(ObjectId, Option<ObjectId>)> {
    let name = edit.name.as_bstr().to_string();
    let commit = parse_id(name.trim_start_matches(REPLACE))?;
    let stand_in = match &edit.change {
        Change::Update {
            new: Target::Object(id),
            ..
        } => Some(*id),
        _ => None,
    };

    Ok((commit, stand_in))
}

/// Writes `edits`, which set or remove refs/replace/<commit> for the view of `repo`. With more
/// than one worktree, they set the stand-ins of this worktree alone. A commit that gets its first
/// stand-in of any view gets one in the view of every other worktree too.
pub fn write_stand_ins(repo: &Repo, edits: Vec<RefEdit>) -> Result<()> {
    if edits.is_empty() {
        return Ok(());
    }

    if !linked(repo)? {
        return repo.update_packed_refs(edits);
    }

    let present: HashSet<String> = repo.ref_names(REPLACE)?.into_iter().collect();
    let mut viewers = Vec::new();

    for other in others(repo)? {
        let viewer = Repo::new(&other.dir)?;

        viewers.push((other, viewer));
    }

    let mut copies = Vec::new();
    let mut targets = Vec::new();
    let mut symbolic = Vec::new();

    for edit in &edits {
        let (commit, stand_in) = replaced(edit)?;
        let name = format!("{TARGETS}{commit}");

        if !present.contains(&format!("{REPLACE}{commit}")) {
            // A commit without a stand-in in any view needs no ref at all.
            if stand_in.is_none() {
                continue;
            }

            for (other, viewer) in &viewers {
                let theirs = stand_in_for(viewer, commit)?;
                let their_name = format!("{}{name}", other.prefix);

                targets.push(target(repo, &their_name, commit, theirs, &mut copies)?);
            }

            symbolic.push(symbolic_ref(&format!("{REPLACE}{commit}"), &name)?);
        }

        targets.push(target(repo, &name, commit, stand_in, &mut copies)?);
    }

    // Each ref is only written once the ref it leads to is there.
    repo.update_packed_refs(copies)?;
    repo.update_refs(targets)?;
    repo.update_refs(symbolic)
}

/// Sets up the worktrees that git added since this program last looked, and the stand-ins for the
/// number of worktrees the clone has. A new worktree gets the view of `repo`. The stand-ins of a
/// clone that has just got its second worktree become symbolic refs, and those of a clone that has
/// one worktree again become packed stand-ins. The reference-transaction hook runs this when `git
/// worktree add` writes the HEAD of the new worktree, which is before git checks out its files,
/// and every `git ws` command runs it too.
pub fn adopt(repo: &Repo) -> Result<()> {
    if !linked(repo)? {
        return unlink(repo);
    }

    let others = others(repo)?;
    let mut new = Vec::new();

    for other in others {
        if Repo::new(&other.dir)?
            .view_setting(VIEW_PATH, "ws.path")
            .is_none()
        {
            new.push(other);
        }
    }

    if new.is_empty() {
        return Ok(());
    }

    let path = repo.view_setting(VIEW_PATH, "ws.path").unwrap_or_default();
    let local = repo.view_setting(VIEW_LOCAL, "ws.local").as_deref() == Some("true");
    let layout = std::fs::read(Path::new(&repo.dir).join(LAYOUT)).ok();

    for other in &new {
        Repo::new(&other.dir)?.set_view(&path, local)?;

        if let Some(layout) = &layout {
            std::fs::write(Path::new(&other.dir).join(LAYOUT), layout)?;
        }
    }

    let plain = repo.refs(REPLACE)?;
    let mut copies = Vec::new();
    let mut targets = Vec::new();

    // The clone had one worktree so far, and its stand-ins are the ones of `repo`.
    if !plain.is_empty() {
        let mut symbolic = Vec::new();

        for (name, stand_in) in &plain {
            let commit = parse_id(name.trim_start_matches(REPLACE))?;
            let target_name = format!("{TARGETS}{commit}");

            targets.push(set_ref(&target_name, *stand_in, None)?);

            for other in &new {
                targets.push(set_ref(
                    &format!("{}{target_name}", other.prefix),
                    *stand_in,
                    None,
                )?);
            }

            symbolic.push(symbolic_ref(name, &target_name)?);
        }

        // The symbolic refs hide the packed ones until `unlink` packs them again.
        repo.update_refs(targets)?;

        return repo.update_refs(symbolic);
    }

    for name in repo.ref_names(REPLACE)? {
        let commit = parse_id(name.trim_start_matches(REPLACE))?;
        let target_name = format!("{TARGETS}{commit}");
        let mine = repo.find_ref(&target_name)?;

        for other in &new {
            let their_name = format!("{}{target_name}", other.prefix);

            targets.push(target(repo, &their_name, commit, mine, &mut copies)?);
        }
    }

    repo.update_packed_refs(copies)?;
    repo.update_refs(targets)
}

/// Turns the symbolic stand-ins back into packed ones, in a clone that has one worktree again.
fn unlink(repo: &Repo) -> Result<()> {
    let mine = repo.ref_names(TARGETS)?;

    if mine.is_empty() {
        return Ok(());
    }

    let mut edits = Vec::new();

    for name in repo.ref_names(REPLACE)? {
        let commit = parse_id(name.trim_start_matches(REPLACE))?;

        edits.push(match repo.find_ref(&format!("{TARGETS}{commit}"))? {
            Some(stand_in) => set_ref(&name, stand_in, None)?,
            None => delete_ref(&name)?,
        });
    }

    // A packed stand-in takes the place of the symbolic ref, which git reads first.
    repo.update_packed_refs(edits)?;

    let mut gone = Vec::new();

    for name in mine.iter().chain(&repo.ref_names(COPIES)?) {
        gone.push(delete_ref(name)?);
    }

    repo.update_refs(gone)
}
