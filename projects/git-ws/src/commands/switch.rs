//! `git ws switch`, `op`, `edit`, `rev-parse` and `status`: what the clone shows.

use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use gix::ObjectId;
use gix::refs::transaction::RefEdit;
use toml_edit::{Array, DocumentMut, TableLike, Value};

use crate::cancel;
use crate::carry::{PARKED, apply_work, park, restore, save_work, saved_work};
use crate::commands::setup::install;
use crate::fetch::{self, download, stand_in, stand_ins};
use crate::journal::{self, Journal, MARKED, STASH, switched_refs};
use crate::layout::{
    LOCAL, Mappings, SPARSE_EXCLUDE, from_top, join, mono_path, parse_mappings, project,
    shown_path, stored, with_local,
};
use crate::oplog::{self, DateFormat, HeadState, OplogEntry, QUIET, read_view, undone, view_spec};
use crate::push::{CARRIED, brought, mono_of, read_carried, to_mono, unpushed};
use crate::repo::{
    HEADS, LAYOUT, MONO, Paint, Repo, delete_ref, git_command, paint, parse_id, print_lines,
    report, run, set_ref, step, top_dir, trace, workspace_dir, worktree,
};
use crate::worktrees::{self, write_stand_ins};

/// The .workspace.toml text that the project at `path` is laid out by on the monorepo commit
/// `commit`, with the mappings of the checkout's own file. `old` and `old_layout` are what the
/// clone shows now. `on_disk` says that `commit` is checked out, so that a .workspace.toml in
/// the files counts before the committed one.
fn asked_layout(
    repo: &Repo,
    top: &str,
    old: Option<&str>,
    old_layout: &Mappings,
    path: &str,
    commit: ObjectId,
    on_disk: bool,
) -> Result<Vec<u8>> {
    // A .workspace.toml that was edited in that project and not committed counts. It is in the
    // files that are shown now, or in the changes saved at an earlier switch.
    let toml_path = join(path, ".workspace.toml");
    let here = shown_path(old, old_layout, &toml_path, false)
        .filter(|_| on_disk)
        .and_then(|shown| std::fs::read(Path::new(top).join(shown)).ok());
    let saved = match saved_work(repo)? {
        Some(work) => repo.entry(work, &toml_path)?,
        None => None,
    };

    let toml = match (here, saved) {
        (Some(text), _) => Some(text),
        (None, Some(toml)) => Some(repo.read_blob(toml.oid)?),
        (None, None) => match repo.entry(commit, &toml_path)? {
            Some(toml) => Some(repo.read_blob(toml.oid)?),
            None => None,
        },
    };

    // The checkout's own file is where the old layout shows the project's folder, or set aside
    // by an earlier switch to a layout that does not show it.
    let name = join(path, LOCAL);
    let shown = shown_path(old, old_layout, &name, false);
    let files = [
        shown.map(|shown| Path::new(top).join(shown)),
        Some(Path::new(&repo.dir).join(PARKED).join(&name)),
    ];
    let local = files
        .iter()
        .flatten()
        .find_map(|file| std::fs::read(file).ok());

    // The checkout's own file is enough for a workspace that nobody else gets.
    match (toml, local) {
        (Some(toml), Some(local)) => with_local(&toml, &local),
        (Some(toml), None) => Ok(toml),
        (None, Some(local)) => with_local(b"", &local),
        (None, None) => {
            bail!("no .workspace.toml at '/{path}', and no {LOCAL} in this checkout")
        }
    }
}

/// Changes what the clone shows: the project at `path`, or the whole monorepo without one.
/// Commits that are not pushed, changed files and untracked files all come along. `edited` is
/// the text of a .workspace.toml to lay the project out by, when it is not the committed one.
pub fn switch_to(path: Option<String>, edited: Option<Vec<u8>>) -> Result<()> {
    let mut repo = Repo::new(&workspace_dir()?)?;
    let top = top_dir()?;
    let old = repo.workspace_path();
    let old_layout = repo.layout();
    let layout_file = Path::new(&repo.dir).join(LAYOUT);
    let head = repo.git.head_id()?.detach();
    let mut head_mono = head;
    let mut tips = Vec::new();
    let mut moves = Vec::new();

    let linked = worktrees::linked(&repo)?;
    let on = repo.git.head_name()?.map(|name| name.as_bstr().to_string());

    // A commit that is not pushed was made in the old layout. Here it becomes the monorepo
    // commit that a push would make of it, which every layout can show.
    for (name, tip) in repo.refs("refs/heads/")? {
        // shortcut: with more than one worktree, a commit that git wrote without the hooks on a
        // branch that is not checked out here may be in the layout of another view. Its branch
        // gets no stand-ins until the worktree that made it runs `git ws`.
        if linked && on.as_ref() != Some(&name) {
            if unpushed(&repo, tip, &[])?
                .iter()
                .all(|(_, is_mono)| *is_mono)
            {
                tips.push(tip);
            }

            continue;
        }

        let (mono, _) = to_mono(&mut repo, tip, old.as_deref())?;

        // A branch that is not built on a commit of the workspace stays where it is.
        let mono = mono.unwrap_or(tip);

        if tip == head {
            head_mono = mono;
        }

        if mono != tip {
            moves.push(set_ref(&name, mono, Some(tip))?);
        }

        tips.push(mono);
    }

    // `catch_up` has turned HEAD without a branch and the stash entries into monorepo commits
    // already. Their commits that are not pushed need stand-ins in the new layout too.
    if repo.git.head_name()?.is_none() {
        if let Some(old) = &old
            && flushed(&mut repo, head, old)?.is_some()
        {
            bail!(
                "HEAD is on {}, which is still in the layout of the view. Run `git ws status` to turn it into a commit of the monorepo",
                head.to_hex_with_len(8)
            );
        }

        tips.push(head);
    }

    let entries = stash_entries(&repo)?;
    let made = stashed_in_view(&repo, &entries, old.as_deref())?;

    // shortcut: an entry that was made in another view keeps that layout. Only an entry of an
    // earlier version of this program can be one, because `catch_up` turns every entry of the
    // view into commits of the monorepo before a switch.
    for (entry, made) in entries.iter().zip(made) {
        if made == Stash::Monorepo {
            tips.push(entry.commit);
        }
    }

    let text = match (&path, edited) {
        (None, _) => Vec::new(),
        (Some(_), Some(text)) => text,
        (Some(path), None) => asked_layout(
            &repo,
            &top,
            old.as_deref(),
            &old_layout,
            path,
            head_mono,
            true,
        )?,
    };

    // The commits of such a workspace have no .workspace.toml to tell them by.
    let local_only = match &path {
        Some(path) => repo
            .entry(head_mono, &join(path, ".workspace.toml"))?
            .is_none(),
        None => false,
    };

    if path.is_some() {
        repo.check_workspace_toml(head_mono, &text)?;
    }

    let new_layout: Mappings = parse_mappings(&text).into();

    repo.set_layout(new_layout.clone());

    let mut replace = Vec::new();
    let mut carried = Vec::new();

    if let Some(path) = &path {
        step(&format!("preparing the commits that contain /{path}"));
        replace = stand_ins(&mut repo, path, true, &HashSet::new())?;

        let (more, commits) = not_pushed(&repo, &tips, path)?;

        replace.extend(more);
        carried = commits;
    }

    trace("the commits are prepared");

    let shown = match &path {
        Some(path) => repo
            .workspace_tree(head_mono, path)?
            .with_context(|| format!("/{path} cannot be shown"))?,
        None => repo.tree_of(head_mono)?,
    };

    download(&repo, shown)?;

    // A file that was written again with the same content looks changed until git compares
    // it. `git stash create` then fails without a message, once, so git compares first.
    worktree(&top, &["update-index", "-q", "--refresh"])?;

    let before = switched_refs(&repo)?;
    let offered: Vec<String> = before
        .keys()
        .filter_map(|name| name.strip_prefix(HEADS))
        .map(str::to_string)
        .collect();

    // Everything above only added objects, so a cancel up to here changes nothing. The steps
    // below are short and need no network. A cancel waits for them, so no half switched
    // folder is left behind.
    cancel::ignore()?;

    let mut stash = String::new();

    let remade: HashSet<String> = replace
        .iter()
        .map(|edit| edit.name.as_bstr().to_string())
        .collect();

    // shortcut: the stand-ins of the old project are thrown away, so switching back makes them
    // all again. Upgrade by keeping them under a ref of their own for each project.
    for name in before.keys() {
        if name.starts_with("refs/replace/") && !remade.contains(name) {
            replace.push(delete_ref(name)?);
        }
    }

    // From here on `git ws repair` undoes the switch if this one is killed.
    let mut journal = Journal::start(&repo, &before, old.as_deref())?;

    let change = || -> Result<()> {
        // Git cannot stash a file that is only marked to be added, as `git add -N` marks it.
        // The mark is taken off, so the file is untracked and is set aside like the others.
        let marked = worktree(
            &top,
            &["diff-files", "--name-only", "-z", "--diff-filter=A"],
        )?;

        if !marked.is_empty() {
            let mut unmark = vec!["rm", "--cached", "-q", "--"];

            unmark.extend(marked.split('\0').filter(|path| !path.is_empty()));
            journal.note(MARKED, &marked)?;
            worktree(&top, &unmark)?;
        }

        // By default git does not sync a loose object to the disk. After a power cut the stash
        // can be the only copy of the changed files, so git is told to sync its objects.
        stash = worktree(&top, &["-c", "core.fsync=loose-object", "stash", "create"])?;
        journal.note(STASH, &stash)?;

        // Nothing in the folder is thrown away. Changed files go into a ref and untracked
        // files into the git directory, and both come back where the new layout shows them.
        repo.set_layout(old_layout.clone());
        trace("saving the changed and the untracked files");
        save_work(&mut repo, &stash, old.as_deref(), head, head_mono)?;
        park(&repo, &top, old.as_deref(), &old_layout, &mut journal)?;
        repo.set_layout(new_layout.clone());
        std::fs::write(&layout_file, &text)?;
        repo.set_view(stored(path.as_deref()), local_only)?;
        install(&mut repo)?;
        trace("writing the refs");
        write_stand_ins(&repo, replace)?;
        fetch::offer(&repo, &offered)?;
        fetch::copy_offer(&repo)?;

        moves.extend(note_carried(&repo, &carried)?);
        repo.update_refs(moves)?;
        journal.files_change()?;
        trace("checking the files out");
        worktree(&top, &["reset", "-q", "--hard"])?;
        trace("bringing the changed and the untracked files back");
        apply_work(&mut repo, &top, path.as_deref(), head_mono)?;

        // shortcut: an untracked file that cannot go back stays in .git/ws-parked, and the
        // switch is not undone for it. The next switch tries again.
        restore(&repo, &top, path.as_deref(), &new_layout, &mut journal)
    };

    if let Err(error) = change() {
        step("the checkout failed, putting everything back");

        if let Err(failure) = journal::undo(&mut repo, &top) {
            bail!(
                "{error:#}\nputting everything back failed too: {failure:#}\nyour changes are in the commit {stash} and in .git/ws-parked. Run `git ws repair`"
            );
        }

        journal::end(&repo)?;

        return Err(error);
    }

    journal::end(&repo)
}

/// The stand-ins of the monorepo commits under `tips` that are not pushed, and those commits.
/// They are not under a branch of the monorepo, so `stand_ins` does not reach them.
fn not_pushed(repo: &Repo, tips: &[ObjectId], path: &str) -> Result<(Vec<RefEdit>, Vec<ObjectId>)> {
    let pushed: Vec<ObjectId> = repo.refs(MONO)?.into_iter().map(|(_, id)| id).collect();
    let mut replace = Vec::new();
    let mut commits = Vec::new();

    for (commit, parents) in repo.ahead(tips, &pushed)? {
        if let Some(edit) = stand_in(repo, commit, &parents, path)? {
            replace.push(edit);
        }

        commits.push(commit);
    }

    Ok((replace, commits))
}

/// Notes each of the monorepo commits `carried` with itself, and returns the refs that keep them.
fn note_carried(repo: &Repo, carried: &[ObjectId]) -> Result<Vec<RefEdit>> {
    let mut kept = Vec::new();

    for mono in carried {
        let id = mono.to_string();

        // The note tells a commit that was brought along from one made in the workspace. Git
        // copies it to the commit that an amend or a rebase makes, and a push reads there what
        // else the first commit changed. The hooks in checkout.rs refuse those commands for a
        // commit that changes files outside the workspace, so the push only has something to add
        // for one that got past them. The ref keeps the commit after the branch has left it.
        let note = ["notes", "--ref", CARRIED, "add", "-f", "-m", &id, &id];

        repo.output(&note, None)?;
        kept.push(set_ref(&format!("refs/ws/kept/{id}"), *mono, None)?);
    }

    Ok(kept)
}

/// Flushes the local branch `rev`, or the branch that is checked out, or HEAD without a branch.
/// A commit that is not flushed is in the layout of the view, and git only wrote it a moment ago.
fn flush_named(repo: &mut Repo, rev: Option<&str>) -> Result<()> {
    let Some(path) = repo.workspace_path() else {
        return Ok(());
    };

    let target = match rev {
        // A commit or a remote branch in front of the colon has nothing to move.
        Some(rev) => {
            let name = format!("refs/heads/{rev}");

            repo.find_ref(&name)?.map(|tip| (name, tip))
        }
        None => {
            let name = match repo.git.head_name()? {
                Some(name) => name.as_bstr().to_string(),
                None => "HEAD".to_string(),
            };

            Some((name, repo.git.head_id()?.detach()))
        }
    };

    let Some((name, tip)) = target else {
        return Ok(());
    };

    let Some(mono) = flushed(repo, tip, &path)? else {
        return Ok(());
    };

    move_onto(repo, &path, vec![(name, tip, mono)], &[])
}

/// The monorepo commit that `commit` becomes, or None if it is one already. None as well for a
/// commit that is not built on a commit of the workspace, which stays where it is, as at a switch.
fn flushed(repo: &mut Repo, commit: ObjectId, path: &str) -> Result<Option<ObjectId>> {
    // Only a monorepo commit has a stand-in. This saves reading the notes for most refs.
    if repo.stand_in(commit)?.is_some() {
        return Ok(None);
    }

    Ok(mono_of(repo, commit, Some(path))?.filter(|mono| *mono != commit))
}

/// Moves each ref of `moves` from its commit onto its monorepo commit. Those and the monorepo
/// commits `more` get stand-ins in the layout of the project at `path` first.
fn move_onto(
    repo: &mut Repo,
    path: &str,
    moves: Vec<(String, ObjectId, ObjectId)>,
    more: &[ObjectId],
) -> Result<()> {
    let mut monos: Vec<ObjectId> = moves.iter().map(|(_, _, mono)| *mono).collect();

    monos.extend(more);

    let (replace, carried) = not_pushed(repo, &monos, path)?;
    let mut edits = Vec::new();

    for (name, tip, mono) in moves {
        edits.push(set_ref(&name, mono, Some(tip))?);
    }

    // The stand-ins come first. A branch on a commit without one would show the files of the
    // whole monorepo.
    write_stand_ins(repo, replace)?;
    edits.extend(note_carried(repo, &carried)?);
    repo.update_refs(edits)
}

/// The refs where git writes commits in the layout of this view, each with its commit: HEAD
/// without a branch, and every branch. With more than one worktree it is only the ref that HEAD
/// is on, because a commit on another branch may be in the layout of another worktree's view.
fn local_tips(repo: &Repo) -> Result<Vec<(String, ObjectId)>> {
    let head = repo.git.head_id()?.detach();
    let name = match repo.git.head_name()? {
        Some(name) => name.as_bstr().to_string(),
        None => "HEAD".to_string(),
    };

    if worktrees::linked(repo)? {
        return Ok(vec![(name, head)]);
    }

    let mut tips = repo.refs("refs/heads/")?;

    if name == "HEAD" {
        tips.push((name, head));
    }

    Ok(tips)
}

const STASH_REF: &str = "refs/stash";

/// An entry of `git stash list`.
struct Stashed {
    commit: ObjectId,
    message: String,

    /// When it was made, in seconds since 1970.
    time: i64,
}

/// The entries of `git stash list`, the oldest first.
fn stash_entries(repo: &Repo) -> Result<Vec<Stashed>> {
    let Some(stash) = repo.git.try_find_reference(STASH_REF)? else {
        return Ok(Vec::new());
    };

    let mut log = stash.log_iter();
    let Some(lines) = log.rev()? else {
        return Ok(Vec::new());
    };

    let mut entries = Vec::new();

    for line in lines {
        let line = line.map_err(|error| anyhow!("cannot read the stash list: {error}"))?;

        entries.push(Stashed {
            commit: line.new_oid,
            message: line.message.to_string(),
            time: line.signature.time.seconds,
        });
    }

    entries.reverse();

    Ok(entries)
}

/// Turns every commit that git wrote in the layout of the view into the commit of the monorepo
/// that a push would make of it. These are the commits under HEAD, the branches and the stash
/// entries. A stash entry is made on the commit that was checked out, so `git stash pop` in
/// another view would read the two in different layouts. Returns the names of the refs that moved.
/// A ref whose commits cannot become commits of the monorepo stays, with a warning.
fn flush_all(repo: &mut Repo) -> Result<Vec<String>> {
    let Some(path) = repo.workspace_path() else {
        note_whole(repo)?;

        return Ok(Vec::new());
    };

    let mut moves = Vec::new();

    for (name, tip) in local_tips(repo)? {
        match flushed(repo, tip, &path) {
            Ok(Some(mono)) => moves.push((name, tip, mono)),
            Ok(None) => {}
            Err(error) => report(&error.context(format!(
                "{} stays in the layout of the view, and a push refuses it",
                name.strip_prefix("refs/heads/").unwrap_or(&name)
            ))),
        }
    }

    let entries = stash_entries(repo)?;
    let in_view = stashed_in_view(repo, &entries, Some(&path))?;
    let mut stash = Vec::new();
    let mut changed = Vec::new();

    for (index, entry) in entries.iter().enumerate() {
        let shown = entries.len() - 1 - index;
        let mono = match in_view[index] {
            Stash::Here => flushed(repo, entry.commit, &path).unwrap_or_else(|error| {
                report(&error.context(format!(
                    "stash@{{{shown}}} stays in the layout of the view, so a `git stash pop` in another view takes it apart"
                )));

                None
            }),
            Stash::Monorepo | Stash::Elsewhere => None,
        };

        changed.extend(mono);
        stash.push((mono.unwrap_or(entry.commit), entry.message.clone()));
    }

    let moved = moves.iter().map(|(name, _, _)| name.clone()).collect();

    if moves.is_empty() && changed.is_empty() {
        return Ok(moved);
    }

    move_onto(repo, &path, moves, &changed)?;

    if !changed.is_empty() {
        rewrite_stash(entries.len(), &stash)?;
    }

    Ok(moved)
}

/// Notes the commits that git made while the whole monorepo is shown, which are monorepo commits
/// as they are. They get no stand-in, so without the note the post-checkout hook of a linked
/// worktree takes them for commits in the layout of another view and takes the checkout back.
fn note_whole(repo: &mut Repo) -> Result<()> {
    let mut made = Vec::new();

    for (_, tip) in local_tips(repo)? {
        let commits = unpushed(repo, tip, &made)?;

        made.extend(
            commits
                .into_iter()
                .filter(|(_, is_mono)| !is_mono)
                .map(|(commit, _)| commit),
        );
    }

    if made.is_empty() {
        return Ok(());
    }

    let kept = note_carried(repo, &made)?;

    repo.update_refs(kept)
}

/// Where a stash entry was made, which is the layout of its commits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stash {
    /// In the view at the path that `stashed_in_view` was given. Its commits may be in the layout
    /// of that view.
    Here,

    /// In the monorepo layout already: made while the whole monorepo was shown, or turned into
    /// commits of the monorepo since.
    Monorepo,

    /// In another view. It is left as it is, because only that view can read it.
    Elsewhere,
}

/// Where each of the stash entries `entries` was made, for the clone that shows the project at
/// `path` with its layout now. The op log has the view that was shown when an entry was made.
fn stashed_in_view(repo: &Repo, entries: &[Stashed], path: Option<&str>) -> Result<Vec<Stash>> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }

    let carried = read_carried(repo)?;
    let log = oplog::entries(repo)?;
    let view = match path {
        Some(path) => Some(
            repo.git
                .write_blob(view_spec(path, &repo.layout())?)?
                .detach(),
        ),
        None => None,
    };
    let mut found = Vec::new();

    for entry in entries {
        // The op log is the newest first. Every change of the view writes the view before it
        // first, so an entry older than the whole op log was made in its oldest view, and one in
        // a clone without an op log in the view that is shown.
        let then = log
            .iter()
            .find(|state| state.time.seconds <= entry.time)
            .or(log.last())
            .map_or(view, |state| state.view);
        let here = then == view;

        let made = if brought(repo, &carried, entry.commit)? || (here && path.is_none()) {
            Stash::Monorepo
        } else if here {
            Stash::Here
        } else {
            Stash::Elsewhere
        };

        found.push(made);
    }

    Ok(found)
}

/// Writes the stash list again as `stash`, the oldest first, over the `count` entries it has.
/// Git keeps the list as the reflog of refs/stash. The new entries go on top before the old ones
/// are dropped, so a kill in between leaves both and loses none.
fn rewrite_stash(count: usize, stash: &[(ObjectId, String)]) -> Result<()> {
    let top = top_dir()?;

    for (commit, message) in stash {
        worktree(
            &top,
            &["stash", "store", "-q", "-m", message, &commit.to_string()],
        )?;
    }

    let oldest = format!("stash@{{{}}}", stash.len());

    for _ in 0..count {
        worktree(&top, &["stash", "drop", "-q", &oldest])?;
    }

    Ok(())
}

/// Catches up with what git did while the hooks of the workspace did not run: with
/// `core.hooksPath` set, from a tool that runs no hooks, or after a hook failed. Hooks that are
/// missing or start another program are written again, and commits that git wrote in the layout
/// of the view become commits of the monorepo. Every `git ws` command runs this first, and it
/// only warns, so the command goes on.
pub fn catch_up(dir: &str) {
    let caught = || -> Result<()> {
        let mut repo = Repo::new(dir)?;

        // A plain clone has no hooks of a workspace to write.
        if repo.config("ws.replace").is_none() || journal::half_switched(dir) {
            return Ok(());
        }

        if repo.config("core.hooksPath").is_some() {
            step(
                "warning: core.hooksPath is set, so git runs none of the hooks of the workspace. Each `git ws` command catches up with what git did",
            );
        }

        install(&mut repo)?;
        worktrees::adopt(&repo)?;

        let moved = flush_all(&mut repo)?;

        if !moved.is_empty() {
            let names: Vec<&str> = moved
                .iter()
                .map(|name| name.strip_prefix("refs/heads/").unwrap_or(name))
                .collect();

            step(&format!(
                "git made commits on {} without the hooks of the workspace. They are commits of the monorepo now",
                names.join(", ")
            ));
        }

        Ok(())
    };

    if let Err(error) = caught() {
        report(&error.context("git ws could not catch up with what git did without its hooks"));
    }
}

/// `git ws op log`: the states that the clone has shown, the newest first. `count` is how many
/// to list. With `porcelain` each is a record of fields with tabs between them, and with `nul`
/// a record ends in a NUL.
pub fn op_log(count: Option<usize>, date: DateFormat, porcelain: bool, nul: bool) -> Result<()> {
    let mut repo = Repo::new(&workspace_dir()?)?;

    oplog::sync(&mut repo)?;

    let mut entries = oplog::entries(&repo)?;

    entries.truncate(count.unwrap_or(usize::MAX));

    if !porcelain {
        print_lines(&oplog::listing(&repo, &entries, date));

        return Ok(());
    }

    let end = if nul { '\0' } else { '\n' };
    let records: String = oplog::porcelain(&repo, &entries)
        .iter()
        .map(|record| format!("{record}{end}"))
        .collect();

    // A reader such as `head` closes the pipe before the end.
    std::io::stdout().write_all(records.as_bytes()).ok();

    Ok(())
}

/// The .workspace.toml text that the files at the top of the checkout ask for: the project's
/// .workspace.toml, with the mappings of the checkout's own file if there is one. Either file is
/// enough.
fn wanted(top: &str) -> Result<Vec<u8>> {
    let text = std::fs::read(Path::new(top).join(".workspace.toml"));
    let local = std::fs::read(Path::new(top).join(LOCAL));

    match (text, local) {
        (Ok(text), Ok(local)) => with_local(&text, &local),
        (Ok(text), Err(_)) => Ok(text),
        (Err(_), Ok(local)) => with_local(b"", &local),
        (Err(_), Err(_)) => bail!("this workspace has no .workspace.toml and no {LOCAL}"),
    }
}

/// `git ws status`: what the clone shows now. An edited .workspace.toml only counts after `git ws switch`.
pub fn status() -> Result<()> {
    let mut repo = Repo::new(&workspace_dir()?)?;

    oplog::sync(&mut repo)?;

    let now = oplog::current(&mut repo)?;
    let path = repo.workspace_path();
    let layout = repo.layout();

    // The first line is a line of `git ws op log` without what names the entry.
    let mut lines = vec![oplog::shown(&repo, &now)];

    // The whole monorepo has every file at its own place.
    let Some(path) = path else {
        print_lines(&lines);

        return Ok(());
    };

    let top = top_dir()?;
    let local = std::fs::read(Path::new(&top).join(LOCAL))
        .map(|text| parse_mappings(&text))
        .unwrap_or_default();

    // The files at the top ask for these mappings. with_local refuses a file that cannot be read,
    // which parse_mappings would take for one without mappings.
    let asked = wanted(&top)
        .and_then(|text| with_local(&text, b""))
        .map(|text| parse_mappings(&text));
    let keys = layout.iter().chain(asked.iter().flatten());
    let width = keys.map(|(key, _)| key.len()).max().unwrap_or(1);
    let from = |source: &str| paint(Paint::Dim, &format!("from /{source}"));

    let row = |mapping: &(String, String)| {
        let (key, value) = mapping;
        let mark = if local.contains(mapping) {
            format!("  {}", paint(Paint::Local, "local"))
        } else {
            String::new()
        };

        // A folder that is left out is a key without a value.
        let source = if value.is_empty() {
            paint(Paint::Dim, "left out")
        } else {
            from(value)
        };

        format!("{key:<width$}  {source}{mark}")
    };

    lines.push(format!("  {:<width$}  {}", ".", from(&path)));
    lines.extend(layout.iter().map(|mapping| format!("  {}", row(mapping))));

    match asked {
        Ok(asked) if asked != *layout => {
            let hint = "the mappings have changed. `git ws switch` lays the workspace out by them:";
            let gone = layout.iter().filter(|mapping| !asked.contains(mapping));
            let new = asked.iter().filter(|mapping| !layout.contains(mapping));

            lines.push(paint(Paint::Hint, hint));
            lines.extend(
                gone.map(|mapping| format!("{} {}", paint(Paint::Removed, "-"), row(mapping))),
            );
            lines.extend(
                new.map(|mapping| format!("{} {}", paint(Paint::Added, "+"), row(mapping))),
            );
        }
        Ok(_) => {}
        Err(error) => {
            let hint = format!("the mappings cannot be read. {error:#}");

            lines.push(paint(Paint::Hint, &hint));
        }
    }

    print_lines(&lines);

    Ok(())
}

/// True for a path that starts at the current folder. A name such as `.github` is a folder at the
/// top of the monorepo.
fn is_relative(path: &str) -> bool {
    matches!(path, "." | "..") || path.starts_with("./") || path.starts_with("../")
}

/// True for the start of a hash, as git takes it.
fn is_hash(text: &str) -> bool {
    text.len() >= 4
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Checks `rev` out with plain git, which the hooks of the workspace follow: they fetch a branch
/// that is not here yet, and take back one that the workspace cannot show.
fn check_out_commit(repo: &Repo, top: &str, rev: &[&str]) -> Result<()> {
    let name = rev.last().copied().unwrap_or_default();
    let commit = worktree(
        top,
        &["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")],
    )
    .ok();
    let head = repo.git.head_id()?.to_string();

    // Changed files only come along to another project on the commit they were made on. On
    // another commit they are for the user to commit or stash, as before a `git checkout` that
    // would overwrite them. A name that is not here yet is a branch that the hooks fetch.
    if commit.as_deref() != Some(head.as_str())
        && !worktree(top, &["status", "--porcelain", "--untracked-files=no"])?.is_empty()
    {
        bail!(
            "there are changes that are not committed, and {name} is another commit. Commit or stash them first"
        );
    }

    // The hooks only judge a branch. Any other commit that the workspace cannot show would be
    // checked out in the layout of the monorepo, which the switch after this would misread.
    if let Some(commit) = commit
        && let Some(path) = repo.workspace_path()
        && !repo.can_show(parse_id(&commit)?)?
    {
        bail!("/{path} cannot be shown at {name}. Run `git ws stop` first");
    }

    let mut command = git_command();

    command
        .env_remove("GIT_NO_REPLACE_OBJECTS")
        .env(QUIET, "1")
        .args(["-C", top, "checkout", "-q"])
        .args(rev)
        .arg("--");

    run(command)
}

/// What the argument of `git ws switch` names.
enum Named {
    /// The whole monorepo, for `*`.
    Unfiltered,

    /// A view that was shown or asked about before, for its hash and for `-`.
    View(ObjectId),

    /// The project at a location, laid out by its files.
    Location(String),
}

/// The branch or commit in front of the colon of `spec`, and the view after it. The name of a
/// branch or commit has no colon, so the first one ends it.
fn split(spec: &str) -> (Option<&str>, &str) {
    match spec.split_once(':') {
        Some((rev, view)) => (Some(rev).filter(|rev| !rev.is_empty()), view),
        None => (None, spec),
    }
}

/// The view whose hash starts with `name`, if there is one.
fn view_named(repo: &Repo, top: &str, name: &str) -> Option<ObjectId> {
    if !is_hash(name) {
        return None;
    }

    let blob = format!("{name}^{{blob}}");
    let found = worktree(top, &["rev-parse", "-q", "--verify", &blob]).ok()?;
    let view = parse_id(&found).ok()?;

    read_view(repo, view).is_ok().then_some(view)
}

/// The view that the clone showed `count` changes of the view ago, as `@{-N}` counts the branches
/// of git. The outer None is for a log that does not go back that far.
fn previous_view(entries: &[OplogEntry], count: usize) -> Option<Option<ObjectId>> {
    let mut views = entries.iter().map(|entry| entry.view);
    let mut last = views.next()?;
    let mut changes = 0;

    for view in views {
        if view != last {
            changes += 1;
            last = view;
        }

        if changes == count && count > 0 {
            return Some(view);
        }
    }

    None
}

/// What `name` names in the clone that shows `now`, and the name as the action of the op log
/// has it.
fn named(repo: &Repo, top: &str, now: &OplogEntry, name: &str) -> Result<(Named, String)> {
    if name == "*" {
        return Ok((Named::Unfiltered, name.to_string()));
    }

    let back = name
        .strip_prefix('-')
        .filter(|count| count.bytes().all(|byte| byte.is_ascii_digit()));

    if let Some(count) = back {
        let count = if count.is_empty() { 1 } else { count.parse()? };
        let view = previous_view(&oplog::entries(repo)?, count).context("no previous view")?;

        let Some(view) = view else {
            return Ok((Named::Unfiltered, name.to_string()));
        };

        let (location, _) = read_view(repo, view)?;
        let folder = repo.entry(now.rev, &location)?;

        if !folder.is_some_and(|folder| folder.mode.is_tree()) {
            bail!(
                "/{location} is not in the commit that is checked out. `git ws op restore -` goes back to the commit as well"
            );
        }

        return Ok((Named::View(view), name.to_string()));
    }

    let location = if is_relative(name) {
        let here = from_here(&here()?, name).context("the path leads out of this checkout")?;

        // A folder that a mapping shows is the project it comes from.
        mono_path(repo.workspace_path().as_deref(), &repo.layout(), &here)
    } else {
        let location = project(name);

        // A name with a slash in front is always a location.
        if !name.starts_with('/')
            && let Some(view) = view_named(repo, top, name)
        {
            // shortcut: the folder is looked for in the commit that is checked out, also when a
            // branch or commit is in front of the colon.
            let folder = match &location {
                Some(location) => repo.entry(now.rev, location)?,
                None => None,
            };

            if folder.is_some() {
                bail!("ambiguous view '{name}'. /{name} is the location");
            }

            return Ok((Named::View(view), name.to_string()));
        }

        location.context("the view must be a folder inside the monorepo")?
    };

    let shown = format!("/{location}");

    Ok((Named::Location(location), shown))
}

/// The monorepo commit of the branch or commit `rev`, or the one that is checked out without one.
fn commit_named(
    repo: &mut Repo,
    top: &str,
    rev: Option<&str>,
    now: &OplogEntry,
) -> Result<ObjectId> {
    let Some(rev) = rev else {
        return Ok(now.rev);
    };

    let verify = format!("{rev}^{{commit}}");
    let tip = worktree(top, &["rev-parse", "-q", "--verify", &verify])
        .ok()
        .with_context(|| format!("{rev} is not a branch or a commit of this clone"))?;
    let tip = parse_id(&tip)?;
    let shown = repo.workspace_path();

    Ok(mono_of(repo, tip, shown.as_deref())?.unwrap_or(tip))
}

/// `git ws materialize`: prints a commit that has the files of the view `from`, for a push to a
/// repository outside the monorepo. Its parent is the monorepo commit, which brings the history
/// of the monorepo with its own hashes. With `squash` it has no parent, and nothing of the
/// monorepo but the view goes along. A `Git-Workspace:` line at the end of its message names the
/// monorepo commit and the view, as `from` takes them. A push through origin sends the commit as
/// it is.
/// `allow_dirty` goes on with changed files, and `allow_local` lays the view out by the
/// checkout's own mappings and an uncommitted .workspace.toml.
pub fn materialize(
    from: Option<&str>,
    squash: bool,
    allow_dirty: bool,
    allow_local: bool,
) -> Result<()> {
    let mut repo = Repo::new(&workspace_dir()?)?;
    let top = top_dir()?;

    // The commit only has what is committed, so changed files would silently be left out.
    if !allow_dirty && !worktree(&top, &["status", "--porcelain"])?.is_empty() {
        bail!(
            "this workspace has changed or untracked files, which the commit leaves out. Commit them, or pass --allow-dirty"
        );
    }

    let (rev, name) = split(from.unwrap_or_default());

    flush_named(&mut repo, rev)?;
    oplog::sync(&mut repo)?;

    let now = oplog::current(&mut repo)?;
    let commit = commit_named(&mut repo, &top, rev, &now)?;
    let shown = repo.workspace_path();
    let short = commit.to_hex_with_len(7);

    // Without a name it is the view that the clone shows.
    let location = match from {
        None => shown.clone().map(|location| (location, None)),
        Some(_) => match named(&repo, &top, &now, name)?.0 {
            Named::Unfiltered => None,
            Named::View(view) => {
                let (location, text) = read_view(&repo, view)?;

                Some((location, Some(text)))
            }
            Named::Location(location) => Some((location, None)),
        },
    };

    let view = match location {
        None => None,
        Some((location, _)) if allow_local && from.is_none() => Some((location, repo.layout())),
        Some((location, Some(text))) if allow_local => {
            Some((location, parse_mappings(&text).into()))
        }
        Some((location, _)) => {
            let text = if allow_local {
                asked_layout(
                    &repo,
                    &top,
                    shown.as_deref(),
                    &repo.layout(),
                    &location,
                    commit,
                    commit == now.rev,
                )?
            } else {
                let toml = repo
                    .entry(commit, &join(&location, ".workspace.toml"))?
                    .with_context(|| {
                        format!(
                            "/{location} has no .workspace.toml in {short}. --allow-local lays it out by {LOCAL}"
                        )
                    })?;

                repo.read_blob(toml.oid)?
            };

            repo.check_workspace_toml(commit, &text)?;

            Some((location, parse_mappings(&text).into()))
        }
    };

    let (tree, what) = match view {
        Some((location, layout)) => {
            repo.set_layout(layout);

            let tree = repo
                .workspace_tree(commit, &location)?
                .with_context(|| format!("/{location} is not in {short}"))?;

            (tree, format!("/{location}"))
        }
        None => (repo.tree_of(commit)?, "*".to_string()),
    };

    // The commit is the monorepo commit as the view shows it: its author, its dates and its
    // message. The same view of the same commit is then the same commit in every clone.
    let trailer = format!("Git-Workspace: {commit}:{what}");
    let found = repo.git.find_commit(commit)?;

    // A commit has one author. This program is named as the second one, because the author did
    // not make the commit as it is here.
    let message = repo.output(
        &[
            "interpret-trailers",
            "--trailer",
            &trailer,
            "--trailer",
            "Co-authored-by: git-ws <git-ws@noreply.invalid>",
        ],
        Some(found.message_raw()?),
    )?;
    let parents = if squash { Vec::new() } else { vec![commit] };
    let made = repo.rewrite_as(commit, tree, &parents, Some(&message))?;

    // The note says that the commit is in the layout of the monorepo, so a push through origin
    // sends it as it is.
    repo.update_refs(note_carried(&repo, &[made])?)?;
    print_lines(&[made.to_string()]);

    Ok(())
}

/// `git ws rev-parse`: prints the hash of the view that `git ws switch` of the same name would
/// show. The view is written, so that a switch to the hash finds it. shortcut: nothing keeps the
/// view, so git prunes it after two weeks unless a switch has shown it.
pub fn rev_parse(spec: &str) -> Result<()> {
    let mut repo = Repo::new(&workspace_dir()?)?;
    let top = top_dir()?;

    oplog::sync(&mut repo)?;

    let now = oplog::current(&mut repo)?;
    let (rev, name) = split(spec);

    let location = match named(&repo, &top, &now, name)?.0 {
        Named::Unfiltered => {
            print_lines(&["*".to_string()]);

            return Ok(());
        }
        Named::View(view) => {
            print_lines(&[view.to_string()]);

            return Ok(());
        }
        Named::Location(location) => location,
    };

    let shown = repo.workspace_path();
    let commit = commit_named(&mut repo, &top, rev, &now)?;

    let layout = asked_layout(
        &repo,
        &top,
        shown.as_deref(),
        &repo.layout(),
        &location,
        commit,
        commit == now.rev,
    )?;
    let view = repo
        .git
        .write_blob(view_spec(&location, &parse_mappings(&layout))?)?;

    print_lines(&[view.to_string()]);

    Ok(())
}

/// Shows `target` laid out by `text`, unless the clone shows that already. Returns true if the
/// clone shows something else now.
fn show(repo: &Repo, top: &str, target: Option<String>, text: Option<Vec<u8>>) -> Result<bool> {
    let laid_out = text
        .as_ref()
        .is_none_or(|text| parse_mappings(text) == *repo.layout());
    let changes = target != repo.workspace_path() || !laid_out;
    let to_a_project = target.is_some();

    if changes {
        // shortcut: every commit gets a new stand-in, also when only the mappings change. Upgrade
        // by remaking only the commits that have one of the changed folders.
        switch_to(target, text.clone())?;
    }

    // The hooks lay the workspace out by its files after every checkout, merge and rebase. The
    // whole monorepo has no mappings, and the .workspace.toml at its top is the one of the root.
    let files_differ = to_a_project
        && text.is_some_and(|text| {
            wanted(top).is_ok_and(|asked| parse_mappings(&asked) != parse_mappings(&text))
        });

    if files_differ {
        step(
            "the files of the workspace ask for other mappings, and the next `git checkout` or pull lays it out by them. `git ws edit` changes them",
        );
    }

    Ok(changes)
}

/// `git ws switch`: shows the view that `spec` names, on the commit that is checked out. A
/// branch or commit in front of a colon, as in `topic:projects/c`, is checked out first. The view
/// is `*` for the whole monorepo, a location from the top of the monorepo, a path from the
/// current folder if it starts with `./` or `../`, the hash of a view, or `-` for the view that
/// was shown before.
///
/// Without a `spec` it is the view that is shown, from any folder. The location that is shown
/// already is laid out again by its edited .workspace.toml, which is what that is for. The folders that the file maps appear and disappear, and for
/// git only .workspace.toml has changed.
pub fn switch(spec: Option<&str>) -> Result<()> {
    let dir = workspace_dir()?;
    let mut lock = journal::lock()?;

    journal::refuse_half_switched(&dir)?;
    catch_up(&dir);

    let mut repo = Repo::new(&dir)?;
    let top = top_dir()?;

    oplog::sync(&mut repo)?;

    let now = oplog::current(&mut repo)?;
    let (rev, name) = split(spec.unwrap_or_default());

    let (named, shown) = match (spec, repo.workspace_path()) {
        (Some(_), _) => named(&repo, &top, &now, name)?,
        (None, Some(location)) => {
            let shown = format!("/{location}");

            (Named::Location(location), shown)
        }
        (None, None) => (Named::Unfiltered, "*".to_string()),
    };

    let action = match rev {
        Some(rev) => format!("switch {rev}:{shown}"),
        None => format!("switch {shown}"),
    };

    if let Some(rev) = rev {
        // The hooks run `git ws` themselves.
        drop(lock);
        check_out_commit(&repo, &top, &[rev])?;
        lock = journal::lock()?;
        repo = Repo::new(&dir)?;
    }

    let (target, text) = match named {
        Named::Unfiltered => (None, None),
        Named::View(view) => {
            let (location, text) = read_view(&repo, view)?;

            (Some(location), Some(text))
        }
        Named::Location(location) if Some(&location) == repo.workspace_path().as_ref() => {
            let text = wanted(&top)?;

            (Some(location), Some(text))
        }
        Named::Location(location) => (Some(location), None),
    };

    if !show(&repo, &top, target, text)? && rev.is_none() {
        step("nothing has changed");
    }

    oplog::record(&mut Repo::new(&dir)?, &action, false)?;
    drop(lock);

    Ok(())
}

/// Brings back the view, the rev and the head of an entry of the op log. `choose` picks the
/// entry from the log, and gives the action to write for it. No branch is moved: the branch of
/// the entry is checked out while it still sits on the rev, and else the rev without a branch.
/// With `forced` the entry is also written when the clone showed that state already, so that an
/// undo which changes nothing still steps back.
fn restore_entry(
    choose: impl FnOnce(&[OplogEntry]) -> Result<(usize, String)>,
    forced: bool,
) -> Result<()> {
    let dir = workspace_dir()?;
    let mut lock = journal::lock()?;

    journal::refuse_half_switched(&dir)?;
    catch_up(&dir);

    let mut repo = Repo::new(&dir)?;
    let top = top_dir()?;

    oplog::sync(&mut repo)?;

    let entries = oplog::entries(&repo)?;
    let (index, action) = choose(&entries)?;
    let entry = entries
        .get(index)
        .with_context(|| format!("the op log has no @{{{index}}}"))?;
    let now = oplog::current(&mut repo)?;
    let shown = repo.workspace_path();

    let head = match &entry.head {
        HeadState::Branch(name) => {
            // A branch with commits that are not pushed sits on the commit that a push would
            // make of its tip.
            let rev = match repo.find_ref(name)? {
                Some(tip) => mono_of(&mut repo, tip, shown.as_deref())
                    .ok()
                    .flatten()
                    .or(Some(tip)),
                None => None,
            };

            if rev == Some(entry.rev) {
                entry.head.clone()
            } else {
                step(&format!(
                    "warning: {} is not on {} any more, which is checked out without a branch",
                    name.strip_prefix("refs/heads/").unwrap_or(name),
                    entry.rev.to_hex_with_len(7)
                ));

                HeadState::Detached
            }
        }
        HeadState::Detached => HeadState::Detached,
    };

    if now.rev != entry.rev || now.head != head {
        let rev = entry.rev.to_string();
        let checkout = match &head {
            HeadState::Branch(name) => vec![name.strip_prefix("refs/heads/").unwrap_or(name)],
            HeadState::Detached => vec!["--detach", &rev],
        };

        // The hooks run `git ws` themselves.
        drop(lock);
        check_out_commit(&repo, &top, &checkout)?;
        lock = journal::lock()?;
        repo = Repo::new(&dir)?;
    }

    let (target, text) = match entry.view {
        Some(view) => {
            let (location, text) = read_view(&repo, view)?;

            (Some(location), Some(text))
        }
        None => (None, None),
    };

    show(&repo, &top, target, text)?;
    oplog::record(&mut Repo::new(&dir)?, &action, forced)?;
    drop(lock);

    Ok(())
}

/// `git ws op restore`: brings back the state of the entry `entry`, which is `@{n}` as
/// `git ws op log` lists it, or `-` for the entry before the newest.
pub fn op_restore(entry: &str) -> Result<()> {
    let choose = |_: &[OplogEntry]| {
        let index = match entry {
            "-" => 1,
            _ => entry
                .strip_prefix("@{")
                .and_then(|rest| rest.strip_suffix('}'))
                .and_then(|index| index.parse().ok())
                .context("an entry is @{n} as `git ws op log` lists it, or - for the one before")?,
        };

        Ok((index, format!("op restore {entry}")))
    };

    restore_entry(choose, false)
}

/// `git ws op undo`: brings back the state before the one that is shown. After an undo that is
/// the state before the one the undo went back to, so every undo goes one step further back.
pub fn op_undo() -> Result<()> {
    let choose = |entries: &[OplogEntry]| {
        let newest = entries.first();
        let current = newest.and_then(|newest| undone(0, &newest.action));
        let target = current.unwrap_or(0) + 1;

        if target >= entries.len() {
            bail!("nothing to undo");
        }

        Ok((target, format!("op undo @{{{target}}}")))
    };

    restore_entry(choose, true)
}

/// `git ws op redo`: steps forward again after an undo, up to the state that the undos started
/// from. Anything else that writes an entry ends the undos, and then there is nothing to redo.
pub fn op_redo() -> Result<()> {
    let choose = |entries: &[OplogEntry]| {
        let started = entries
            .iter()
            .position(|entry| undone(0, &entry.action).is_none())
            .unwrap_or(entries.len());
        let newest = entries.first();

        match newest.and_then(|newest| undone(0, &newest.action)) {
            Some(current) if current > started => {
                let target = current - 1;

                Ok((target, format!("op redo @{{{target}}}")))
            }
            _ => bail!("nothing to redo"),
        }
    };

    restore_entry(choose, true)
}

/// Lays the project that is shown out by the files at the top of the checkout.
fn lay_out_again(repo: &Repo) -> Result<()> {
    let text = wanted(&top_dir()?)?;

    if parse_mappings(&text) == *repo.layout() {
        step("nothing has changed");

        return Ok(());
    }

    switch_to(Some(repo.shown_project()?), Some(text))
}

/// Ends a `git ws edit` that has changed a file: the workspace is laid out by it with
/// `switch_now`, and stays as it is without.
pub fn edited(switch_now: bool) -> Result<()> {
    if switch_now {
        let dir = workspace_dir()?;
        let laid_out = lay_out_again(&Repo::new(&dir)?);

        // A no to the question of the switch does not take the edit back.
        if laid_out.is_err() {
            step(
                "the edit is kept in its file. `git ws switch`, or the next checkout or pull, lays the workspace out by it",
            );

            return laid_out;
        }

        return oplog::record(&mut Repo::new(&dir)?, "edit", false);
    }

    step("run `git ws switch` to lay the workspace out by this");

    Ok(())
}

/// `path` as a path from the top of the checkout, where `prefix` is the current folder from
/// there. None if it leads out of the checkout.
fn from_here(prefix: &str, path: &str) -> Option<String> {
    let mut parts = Vec::new();

    for part in prefix.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }

    Some(parts.join("/"))
}

/// The current folder as a path from the top of the checkout.
fn here() -> Result<String> {
    worktree(".", &["rev-parse", "--show-prefix"])
}

/// The .workspace.toml or .workspace.local.toml at the top of the checkout, as text and as a
/// document that keeps the comments and the layout of the file when it is changed.
fn read_document(name: &str) -> Result<(Option<String>, DocumentMut)> {
    let old = std::fs::read_to_string(Path::new(&top_dir()?).join(name)).ok();
    let document = old
        .as_deref()
        .unwrap_or_default()
        .parse()
        .with_context(|| name.to_string())?;

    Ok((old, document))
}

/// The file that an edit adds to. A .workspace.toml that a tool writes would lose the edit, so
/// the checkout's own file takes it then, as it does with `local`. It also does in a workspace
/// that has no .workspace.toml, which a new one would hand to everyone at the next commit. With
/// `shared` it is .workspace.toml all the same, which change_document refuses if a tool writes it.
fn file_to_add_to(local: bool, shared: bool) -> Result<&'static str> {
    let (old, document) = read_document(".workspace.toml")?;
    let generated = document.get("generated").is_some();

    Ok(if local || ((generated || old.is_none()) && !shared) {
        LOCAL
    } else {
        ".workspace.toml"
    })
}

/// The file that an edit takes something from: the one that `local` or `shared` names, or else
/// the one that `there` finds the thing in, the checkout's own file first. None if neither has it.
fn file_to_take_from(
    local: bool,
    shared: bool,
    there: impl Fn(&DocumentMut) -> bool,
) -> Result<Option<&'static str>> {
    let (_, own) = read_document(LOCAL)?;
    let (_, everyone) = read_document(".workspace.toml")?;

    Ok(if local || (!shared && there(&own)) {
        Some(LOCAL)
    } else if shared || there(&everyone) {
        Some(".workspace.toml")
    } else {
        None
    })
}

/// Changes the file `name` at the top of the checkout, for `edited` or the next
/// `git ws switch` to lay the workspace out by. A change that the switch would refuse leaves
/// the file as it was.
fn change_document(name: &str, change: impl FnOnce(&mut DocumentMut) -> Result<()>) -> Result<()> {
    let mut repo = Repo::new(&workspace_dir()?)?;
    let project = repo.shown_project()?;
    let top = top_dir()?;
    let file = Path::new(&top).join(name);
    let (old, mut document) = read_document(name)?;

    if let Some(writer) = document.get("generated").and_then(|writer| writer.as_str()) {
        bail!("{name} is written by `{writer}`, so `git ws edit` only changes {LOCAL}");
    }

    change(&mut document)?;

    let head = repo.git.head_id()?.detach();
    let (mono, _) = to_mono(&mut repo, head, Some(&project))?;

    std::fs::write(&file, document.to_string())?;

    let checked =
        wanted(&top).and_then(|text| repo.check_workspace_toml(mono.unwrap_or(head), &text));

    if checked.is_err() {
        match old {
            Some(old) => std::fs::write(&file, old)?,
            None => std::fs::remove_file(&file)?,
        }
    }

    checked
}

fn mappings_of<'a>(document: &'a mut DocumentMut, name: &str) -> Result<&'a mut dyn TableLike> {
    document
        .entry("mappings")
        .or_insert_with(toml_edit::table)
        .as_table_like_mut()
        .with_context(|| format!("`mappings` in {name} is not a table"))
}

/// `git ws edit add`: adds a mapping that shows a folder or file of the monorepo in the
/// workspace. A `path` that starts with `./` or `../` is from the current folder, and any other
/// is from the top of the monorepo.
pub fn add_mapping(path: &str, to: Option<&str>, local: bool, shared: bool) -> Result<()> {
    let repo = Repo::new(&workspace_dir()?)?;
    let project = repo.shown_project()?;
    let prefix = here()?;

    let source = if is_relative(path) {
        let shown = from_here(&prefix, path).context("the path leads out of this workspace")?;

        mono_path(Some(&project), &repo.layout(), &shown)
    } else {
        from_top(path).context("the path must be a folder or file inside the monorepo")?
    };

    let name = source.rsplit('/').next().unwrap_or_default();
    let to = from_here(&prefix, to.unwrap_or(name))
        .filter(|to| !to.is_empty())
        .context("the place to show it must be inside this workspace")?;
    let file = file_to_add_to(local, shared)?;

    change_document(file, |document| {
        let mappings = mappings_of(document, file)?;

        if mappings.contains_key(&to) {
            bail!("{to} is mapped already in {file}. Take it away with `git ws edit remove {to}`");
        }

        mappings.insert(&to, toml_edit::value(format!("/{source}")));

        Ok(())
    })
}

/// `git ws edit remove`: takes a mapping away. `path` is where it shows something, from the
/// current folder.
pub fn remove_mapping(path: &str, local: bool, shared: bool) -> Result<()> {
    let shown = from_here(&here()?, path).context("the path leads out of this workspace")?;
    let file = file_to_take_from(local, shared, |own| {
        own.get("mappings")
            .and_then(|mappings| mappings.get(&shown))
            .is_some()
    })?
    .with_context(|| format!("nothing is mapped at {shown}"))?;

    change_document(file, |document| {
        mappings_of(document, file)?
            .remove(&shown)
            .with_context(|| format!("nothing is mapped at {shown} in {file}"))?;

        Ok(())
    })
}

/// Where `pattern` is in the `sparse-exclude` list of `document`.
fn excluded_at(document: &DocumentMut, pattern: &str) -> Option<usize> {
    document
        .get(SPARSE_EXCLUDE)?
        .as_array()?
        .iter()
        .position(|entry| entry.as_str() == Some(pattern))
}

/// The spacing and the comments that the file has in front of `entry`.
fn prefix_of(entry: &Value) -> String {
    let prefix = entry.decor().prefix().and_then(|prefix| prefix.as_str());

    prefix.unwrap_or_default().to_string()
}

/// `text` without what is in front of its first line break.
fn after_the_line(text: &str) -> &str {
    text.find('\n').map_or(text, |at| &text[at..])
}

/// Adds `pattern` at the end of `list`, in the form the list is written in.
fn push_entry(list: &mut Array, pattern: &str) {
    let mut entry = Value::from(pattern);
    let last = list.iter().last().map(prefix_of);

    let Some((_, indent)) = last.as_deref().and_then(|prefix| prefix.rsplit_once('\n')) else {
        list.push(entry);

        return;
    };

    // The list has one entry on each line. A comment after the last comma is on the line of
    // the entry before, so it stays in front of the new entry.
    let trailing = list.trailing().as_str().unwrap_or_default().to_string();

    match trailing.rsplit_once('\n') {
        Some((line, closing)) => {
            entry.decor_mut().set_prefix(format!("{line}\n{indent}"));
            list.set_trailing(format!("\n{closing}"));
        }
        None => entry.decor_mut().set_prefix(format!("\n{indent}")),
    }

    list.push_formatted(entry);
}

/// Takes the entry at `index` out of `list`, with the comment on its line. The comment on the
/// line before it is in front of the entry in the file, and that one stays.
fn remove_entry(list: &mut Array, index: usize) {
    let removed = prefix_of(&list.remove(index));
    let kept = removed.split_once('\n').map_or("", |(kept, _)| kept);

    let Some(next) = list.get_mut(index) else {
        let trailing = list.trailing().as_str().unwrap_or_default().to_string();

        list.set_trailing(format!("{kept}{}", after_the_line(&trailing)));

        return;
    };

    let own = prefix_of(next);

    // The second entry of a list on one line has a space in front, which the first has not.
    let own = if index == 0 && own == " " {
        ""
    } else {
        after_the_line(&own)
    };

    next.decor_mut().set_prefix(format!("{kept}{own}"));
}

/// `git ws edit sparse-exclude`: leaves the folders of the project that fit `pattern` out of the
/// workspace, or with `remove` takes that entry away. `pattern` is from the current folder.
pub fn sparse_exclude(pattern: &str, remove: bool, local: bool, shared: bool) -> Result<()> {
    let pattern = from_here(&here()?, pattern)
        .filter(|pattern| !pattern.is_empty())
        .context("the pattern must be for folders inside this workspace")?;

    if remove {
        let file = file_to_take_from(local, shared, |file| excluded_at(file, &pattern).is_some())?
            .with_context(|| format!("{pattern} is not in `{SPARSE_EXCLUDE}`"))?;

        return change_document(file, |document| {
            let index = excluded_at(document, &pattern)
                .with_context(|| format!("{pattern} is not in `{SPARSE_EXCLUDE}` in {file}"))?;
            let list = document[SPARSE_EXCLUDE]
                .as_array_mut()
                .with_context(|| format!("`{SPARSE_EXCLUDE}` is not a list"))?;

            remove_entry(list, index);

            Ok(())
        });
    }

    let file = file_to_add_to(local, shared)?;

    change_document(file, |document| {
        if excluded_at(document, &pattern).is_some() {
            return Ok(());
        }

        let list = document
            .entry(SPARSE_EXCLUDE)
            .or_insert_with(|| toml_edit::value(Array::new()))
            .as_array_mut()
            .with_context(|| format!("`{SPARSE_EXCLUDE}` in {file} is not a list"))?;

        push_entry(list, &pattern);

        Ok(())
    })
}

/// Applies the stash that `--autostash` made for a pull, a merge or a rebase, which git would
/// apply after this hook. Git made it on top of the commit before, and the new layout changes how
/// that commit is shown. So it is applied while both are still shown in the old layout, and the
/// switch carries the changes along. A stash that conflicts is kept in `git stash list`.
fn apply_autostash(repo: &Repo, top: &str) -> Result<()> {
    let dir = Path::new(&repo.dir);
    let files = [
        dir.join("rebase-merge/autostash"),
        dir.join("rebase-apply/autostash"),
    ];
    let found = files
        .iter()
        .find_map(|file| Some((std::fs::read_to_string(file).ok()?, file)));

    // Git forgets the stash first, so that it does not apply it a second time.
    let stash = match found {
        Some((stash, file)) => {
            std::fs::remove_file(file)?;

            stash.trim().to_string()
        }
        None => {
            let Some(stash) = repo.find_ref("MERGE_AUTOSTASH")? else {
                return Ok(());
            };

            repo.output(&["update-ref", "-d", "MERGE_AUTOSTASH"], None)?;

            stash.to_string()
        }
    };

    if worktree(top, &["stash", "apply", "-q", &stash]).is_err() {
        worktree(top, &["stash", "store", "-m", "autostash", &stash])?;
        bail!(
            "the changes that git set aside conflict, and are kept in `git stash list`. Resolve the conflicts, then run `git ws switch`"
        );
    }

    Ok(())
}

/// Lays the workspace out again if a merge, a rebase or a checkout brought another
/// .workspace.toml. It runs in the top folder of the checked out files.
fn follow_files(repo: &Repo) -> Result<()> {
    if repo.workspace_path().is_none() {
        return Ok(());
    }

    let Ok(text) = wanted(".") else {
        return Ok(());
    };

    if parse_mappings(&text) == *repo.layout() {
        return Ok(());
    }

    step("the mappings have changed, laying the workspace out again");
    apply_autostash(repo, &top_dir()?)?;

    // Git points these at its own files for a hook, as paths from this folder. The switch
    // runs git in other folders, where they would lead nowhere.
    let mut again = Command::new(std::env::current_exe()?);

    // The entry of the op log is written below, for what git did.
    again
        .args(["switch", "--yes"])
        .env(QUIET, "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");

    run(again).context("that failed. Run `git ws switch`")
}

/// Runs after a merge, a rebase and a checkout, in the top folder of the checked out files. The
/// op log gets an entry for what git did.
pub fn follow(dir: &str) -> Result<()> {
    // A switch that was killed is put back by `git ws repair`, which reads the clone as the
    // switch left it.
    if journal::half_switched(dir) {
        return Ok(());
    }

    let mut repo = Repo::from_client_hook(dir)?;

    // Git has made the commits already, so a failure only warns, and the push refuses them.
    if let Err(error) = flush_all(&mut repo) {
        report(&error.context("the commits stay in the layout of the view"));
    }

    follow_files(&repo)?;

    oplog::sync(&mut Repo::from_client_hook(dir)?)
}
