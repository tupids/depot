//! `git view switch`, `stop`, `refresh` and `show`: what the clone shows.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use gix::ObjectId;

use crate::cancel;
use crate::carry::{apply_work, park, restore, save_work, saved_work};
use crate::commands::setup::install;
use crate::fetch::{self, download, stand_ins};
use crate::layout::{Mappings, parse_mappings};
use crate::push::{CARRIED, to_mono};
use crate::repo::{
    HEADS, LAYOUT, MONO, Repo, delete_ref, ref_changes, run, set_ref, step, top_dir, view_dir,
    worktree,
};

/// The refs that `switch` changes.
const SWITCHED: [&str; 6] = [
    "refs/heads/",
    "refs/replace/",
    "refs/namespaces/view/",
    "refs/remotes/origin/",
    "refs/view/",
    CARRIED,
];

// shortcut: the list is held in memory to put the refs back after a failure, about 100 bytes
// for each stand-in. Upgrade by keeping a copy of the packed-refs file if that gets too large.
fn switched_refs(repo: &Repo) -> Result<HashMap<String, ObjectId>> {
    let mut found = HashMap::new();

    for prefix in SWITCHED {
        found.extend(repo.refs(prefix)?);
    }

    Ok(found)
}

/// Gives the refs that `switch` changes the values in `before` again.
fn put_back(repo: &Repo, before: &HashMap<String, ObjectId>) -> Result<()> {
    let edits = ref_changes(&switched_refs(repo)?, before)?;

    if edits.is_empty() {
        return Ok(());
    }

    repo.update_packed_refs(edits)
}

/// Changes what the clone shows: the project at `path`, or the whole monorepo without one.
/// Commits that are not pushed, changed files and untracked files all come along. `edited` is
/// the text of a view.toml to lay the project out by, when it is not the committed one.
pub fn switch(path: Option<String>, edited: Option<Vec<u8>>) -> Result<()> {
    let mut repo = Repo::new(&view_dir()?)?;
    let top = top_dir()?;
    let old = repo.view_path();
    let old_layout = repo.layout();
    let layout_file = Path::new(&repo.dir).join(LAYOUT);
    let old_text = std::fs::read(&layout_file).ok();
    let head = repo.git.head_id()?.detach();
    let mut head_mono = head;
    let mut tips = Vec::new();
    let mut moves = Vec::new();

    // A commit that is not pushed was made in the old layout. Here it becomes the monorepo
    // commit that a push would make of it, which every layout can show.
    // shortcut: only branches are handled. A commit on a detached HEAD keeps its old layout.
    for (name, tip) in repo.refs("refs/heads/")? {
        let (mono, _) = to_mono(&mut repo, tip, old.as_deref())?;

        // A branch that is not built on a commit of the view stays where it is.
        let mono = mono.unwrap_or(tip);

        if tip == head {
            head_mono = mono;
        }

        if mono != tip {
            moves.push(set_ref(&name, mono, Some(tip))?);
        }

        tips.push(mono);
    }

    let text = match (&path, edited) {
        (None, _) => Vec::new(),
        (Some(_), Some(text)) => text,
        (Some(path), None) => {
            repo.check_project(head_mono, path)?;

            // A view.toml that was edited in that project and not committed is in the changes
            // saved at an earlier switch.
            let toml_path = format!("{path}/view.toml");
            let saved = match saved_work(&repo)? {
                Some(work) => repo.entry(work, &toml_path)?,
                None => None,
            };

            let toml = match saved {
                Some(toml) => toml,
                None => repo
                    .entry(head_mono, &toml_path)?
                    .with_context(|| format!("{path} has no view.toml in the monorepo"))?,
            };

            repo.read_blob(toml.oid)?
        }
    };

    if path.is_some() {
        repo.check_view_toml(head_mono, &text)?;
    }

    let new_layout: Mappings = parse_mappings(&text).into();

    repo.set_layout(new_layout.clone());

    let mut replace = Vec::new();
    let mut carried = Vec::new();

    if let Some(path) = &path {
        step(&format!("preparing the commits that contain {path}"));
        replace = stand_ins(&mut repo, path, true, &HashSet::new())?;

        // The commits that are not pushed are not under a branch of the monorepo, so they get
        // their stand-ins here.
        let pushed: Vec<ObjectId> = repo.refs(MONO)?.into_iter().map(|(_, id)| id).collect();

        for (commit, parents) in repo.ahead(&tips, &pushed)? {
            if let Some(tree) = repo.view_tree(commit, path)? {
                let stand_in = repo.rewrite(commit, tree, &parents)?;
                let name = format!("refs/replace/{commit}");

                replace.push(set_ref(&name, stand_in, None)?);
            }

            carried.push(commit);
        }
    }

    let shown = match &path {
        Some(path) => repo
            .view_tree(head_mono, path)?
            .with_context(|| format!("{path} cannot be shown"))?,
        None => repo.tree_of(head_mono)?,
    };

    download(&repo, shown)?;

    // A file that was written again with the same content looks changed until git compares
    // it. `git stash create` then fails without a message, once, so git compares first.
    worktree(&top, &["update-index", "-q", "--refresh"])?;

    let stash = worktree(&top, &["stash", "create"])?;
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

    let mut files_changed = false;

    let change = || -> Result<()> {
        // Nothing in the folder is thrown away. Changed files go into a ref and untracked
        // files into the git directory, and both come back where the new layout shows them.
        repo.set_layout(old_layout.clone());
        save_work(&mut repo, &stash, old.as_deref(), head, head_mono)?;
        park(&repo, &top, old.as_deref(), &old_layout)?;
        repo.set_layout(new_layout.clone());
        std::fs::write(&layout_file, &text)?;
        repo.set_config(&[("view.path", path.as_deref().unwrap_or_default())])?;
        install(&mut repo)?;
        repo.update_packed_refs(replace)?;
        fetch::offer(&repo, &offered)?;
        fetch::copy_offer(&repo)?;

        for mono in carried {
            let id = mono.to_string();

            // A rebase or an amend in this view only sees what this view shows of the commit.
            // Git copies the note to the commit it makes, and a push reads there what else the
            // commit changed. The ref keeps the commit after the branch has left it.
            // shortcut: `git cherry-pick` does not copy notes, so a cherry-picked commit keeps
            // only what this view shows. Upgrade with a trailer in the message if that bites.
            let note = ["notes", "--ref", CARRIED, "add", "-f", "-m", &id, &id];

            repo.output(&note, None)?;
            moves.push(set_ref(&format!("refs/view/kept/{id}"), mono, None)?);
        }

        repo.update_refs(moves)?;
        files_changed = true;
        worktree(&top, &["reset", "-q", "--hard"])?;

        apply_work(&mut repo, &top, path.as_deref(), head_mono)
    };

    if let Err(error) = change() {
        step("the switch failed, so everything is put back as it was");

        let mut undo = || -> Result<()> {
            put_back(&repo, &before)?;
            repo.set_config(&[("view.path", old.as_deref().unwrap_or_default())])?;

            match &old_text {
                Some(text) => std::fs::write(&layout_file, text)?,
                None => std::fs::remove_file(&layout_file)?,
            }

            // shortcut: if git failed while it wrote the files of the new layout, the ones it
            // had written stay behind as untracked files. Upgrade by removing the files that
            // are in the new tree and not in the old one.
            if files_changed {
                worktree(&top, &["reset", "-q", "--hard"])?;

                // The stash also holds what was staged.
                if !stash.is_empty() {
                    worktree(&top, &["stash", "apply", "-q", "--index", &stash])?;
                }
            }

            restore(&repo, &top, old.as_deref(), &old_layout)
        };

        if let Err(failure) = undo() {
            bail!(
                "{error:#}\nputting everything back failed too: {failure:#}\nuncommitted changes are in the commit {stash}, and untracked files in .git/view-parked"
            );
        }

        return Err(error);
    }

    // shortcut: an untracked file that cannot go back stays in .git/view-parked, and the
    // switch is not undone for it. The next switch tries again.
    restore(&repo, &top, path.as_deref(), &new_layout)
}

pub fn show() -> Result<()> {
    let repo = Repo::new(&view_dir()?)?;
    let path = repo.shown_project()?;
    let top = top_dir()?;
    let toml =
        std::fs::read(Path::new(&top).join("view.toml")).context("this view has no view.toml")?;
    let mappings = parse_mappings(&toml);
    let width = mappings.iter().map(|(key, _)| key.len()).max().unwrap_or(1);

    match repo.git.head_name()? {
        Some(branch) => println!("{path} on {}", branch.shorten()),
        None => println!("{path}, not on a branch"),
    }

    println!("  {:<width$}  from {path}", ".");

    for (key, value) in mappings {
        let note = if Path::new(&top).join(&key).symlink_metadata().is_ok() {
            ""
        } else {
            ", not there yet. Run `git view refresh`"
        };

        println!("  {key:<width$}  from {value}{note}");
    }

    if parse_mappings(&toml) != *repo.layout() {
        println!("view.toml has changed since the view was laid out. Run `git view refresh`");
    }

    Ok(())
}

/// Lays the view out by the view.toml in this folder. The folders that it maps appear and
/// disappear, and for git only view.toml has changed.
pub fn refresh() -> Result<()> {
    let repo = Repo::new(&view_dir()?)?;
    let path = repo.shown_project()?;
    let top = top_dir()?;
    let text =
        std::fs::read(Path::new(&top).join("view.toml")).context("this view has no view.toml")?;

    if parse_mappings(&text) == *repo.layout() {
        step("the folders already match view.toml");

        return Ok(());
    }

    // shortcut: every commit gets a new stand-in, as in a switch to another project. Upgrade by
    // remaking only the commits that have one of the changed folders.
    switch(Some(path), Some(text))
}

/// Runs after a merge, a rebase and a checkout, in the top folder of the checked out files.
/// Lays the view out again if any of them brought another view.toml.
pub fn follow(dir: &str) -> Result<()> {
    let repo = Repo::from_client_hook(dir)?;

    if repo.view_path().is_none() {
        return Ok(());
    }

    let Ok(text) = std::fs::read("view.toml") else {
        return Ok(());
    };

    if parse_mappings(&text) == *repo.layout() {
        return Ok(());
    }

    step("view.toml has changed, so the view is laid out by it");

    // Git points these at its own files for a hook, as paths from this folder. The refresh
    // runs git in other folders, where they would lead nowhere.
    let mut refresh = Command::new(std::env::current_exe()?);

    refresh
        .arg("refresh")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");

    run(refresh).context("the view is still laid out as before. Run `git view refresh`")
}
