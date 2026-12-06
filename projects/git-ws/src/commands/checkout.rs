//! The hooks that judge what git checks out in a workspace. The post-checkout hook fetches a branch
//! at its first checkout and takes back one that the workspace cannot show. The other hooks refuse
//! a command before it loses a change. A reset, an amend, a rebase, a cherry-pick and a revert are
//! refused for a commit that the workspace only shows a part of. A branch is also kept from moving
//! onto a commit that the workspace cannot show.

use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use gix::ObjectId;

use crate::commands::switch::follow;
use crate::fetch::{fetch_mono, placeholder};
use crate::push::{changes_outside, unpushed};
use crate::repo::{
    FETCH, HEADS, MONO, Repo, capture, delete_ref, git_command, parse_id, report, set_ref, step,
    worktree,
};

/// Fetches the branch `branch`, which the workspace only had a placeholder for, and returns its
/// tip.
fn fetch_branch(repo: &Repo, branch: &str, placeholder: ObjectId) -> Result<ObjectId> {
    let path = repo.workspace_path().unwrap_or_default();
    let tracking = format!("{MONO}{branch}");
    let spec = format!("+refs/heads/{branch}:{tracking}");

    // A branch that is fetched already has a placeholder when the workspace cannot show its tip.
    let tracked = repo.find_ref(&tracking)?.is_some();

    if !tracked && !repo.config_all(FETCH).contains(&spec) {
        repo.output(&["config", "--add", FETCH, &spec], None)?;
    }

    step(&format!("fetching {branch}"));

    let arrive = || -> Result<Option<ObjectId>> {
        // The fetch from origin is silent. This one reads the config again and shows git's
        // progress, because a whole branch can be large.
        fetch_mono(&Repo::from_client_hook(&repo.dir)?, true, &[])?;
        worktree(".", &["fetch", "-q", "origin"])?;

        // The fetch only offers a branch that has the project at its tip.
        Ok(repo
            .find_ref(&format!("{HEADS}{branch}"))?
            .filter(|tip| *tip != placeholder))
    };

    let arrived = arrive();

    if let Ok(Some(tip)) = arrived {
        return Ok(tip);
    }

    let fetched = repo.find_ref(&tracking)?.is_some();
    let unset = ["config", "--fixed-value", "--unset", FETCH];

    // The branch goes back to being a placeholder. Left as it is, every fetch would bring its
    // new commits.
    if !tracked {
        repo.output(&[&unset[..], &[&spec]].concat(), None)?;
        repo.update_refs(vec![
            delete_ref(&tracking)?,
            set_ref(&format!("{HEADS}{branch}"), placeholder, None)?,
        ])?;
    }

    arrived?;

    if fetched {
        bail!("/{path} does not exist on the branch {branch}");
    }

    bail!("the monorepo has no branch {branch} any more");
}

/// Set for the checkout that takes another one back. The hook runs for it too and must not
/// judge it, or two branches that the workspace cannot show would send each other back forever.
const TAKING_BACK: &str = "GIT_WS_TAKING_BACK";

/// Checks out what was checked out before, from the post-checkout hook.
fn take_back() -> Result<()> {
    let mut command = git_command();

    command
        .env_remove("GIT_NO_REPLACE_OBJECTS")
        .env(TAKING_BACK, "1")
        .args(["checkout", "-q", "-"]);

    let output = capture(command, None)?;

    if !output.status.success() {
        bail!(
            "the checkout could not be taken back:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    // The exit code of this hook becomes the exit code of `git checkout`.
    bail!("the checkout was taken back");
}

/// Runs after every `git checkout`, with the commit that is now checked out. A branch that was
/// not fetched yet is fetched here, and the checkout is taken back if it has no workspace.
pub fn post_checkout(dir: &str, new: &str) -> Result<()> {
    if std::env::var_os(TAKING_BACK).is_some() {
        return Ok(());
    }

    let repo = Repo::from_client_hook(dir)?;
    let new = parse_id(new)?;
    let mut branch = None;

    for (name, tip) in repo.refs("refs/remotes/origin/")? {
        let name = name.trim_start_matches("refs/remotes/origin/");

        if tip == new && placeholder(&repo, name)? == new {
            branch = Some(name.to_string());

            break;
        }
    }

    let Some(branch) = branch else {
        // A rebase starts with a checkout. A new layout at that point would move the branch
        // while git still works on it, so it waits for the post-rewrite hook at the end.
        let rebasing = ["rebase-merge", "rebase-apply"]
            .iter()
            .any(|name| Path::new(dir).join(name).exists());

        if rebasing {
            return Ok(());
        }

        // A local branch can sit on a commit of the monorepo that does not have the project, from
        // before the project was shown. Git would check it out in the monorepo's layout.
        // shortcut: a commit that is checked out without a branch is not judged, so an old commit
        // from before the project existed can still be looked at.
        if let Some(path) = repo.workspace_path()
            && let Some(local) = repo.git.head_name()?
            && !repo.can_show(new)?
        {
            step(&format!(
                "/{path} does not exist on the branch {}. Run `git ws stop` for the whole monorepo",
                local.shorten()
            ));

            return take_back();
        }

        return follow(dir);
    };

    let local = repo.git.head_name()?;

    match fetch_branch(&repo, &branch, new) {
        Ok(tip) => {
            let tip = tip.to_string();

            // The local branch was made on the placeholder, which has no files. A second
            // checkout moves it and keeps changed and staged files, which a reset would not.
            match &local {
                Some(local) => {
                    let local = local.shorten().to_string();

                    worktree(".", &["checkout", "-q", "-B", &local, &tip])?
                }
                None => worktree(".", &["checkout", "-q", "--detach", &tip])?,
            };

            step(&format!("on {branch}"));

            Ok(())
        }
        Err(error) => {
            report(&error);

            let back = take_back();

            if let Some(local) = local {
                worktree(".", &["branch", "-q", "-D", &local.shorten().to_string()])?;
            }

            back
        }
    }
}

/// Fails if a commit under `old` that is not under `kept` changes a file which the workspace at
/// `path` does not show. Those are the commits that a branch leaves behind when it moves from `old`
/// to `kept`, and the commits that a rebase onto `kept` makes again. A pushed commit is judged
/// like any other.
fn refuse_half_shown(repo: &mut Repo, old: ObjectId, kept: &[ObjectId], path: &str) -> Result<()> {
    let left = repo.ahead(&[old], kept)?;

    // A commit or a pull moves a branch forward and leaves nothing behind.
    if left.is_empty() {
        return Ok(());
    }

    // A commit made in the workspace is in the layout of the workspace, so its file names are not
    // those of the monorepo. It can only change files that the workspace shows.
    let made_here: HashSet<ObjectId> = unpushed(repo, old, kept)?
        .into_iter()
        .filter_map(|(commit, is_mono)| (!is_mono).then_some(commit))
        .collect();
    let of_the_monorepo = left
        .into_iter()
        .map(|(commit, _)| commit)
        .filter(|commit| !made_here.contains(commit));

    match changes_outside(repo, of_the_monorepo, path)? {
        Some(commit) => Err(half_shown(commit, path)),
        None => Ok(()),
    }
}

/// Fails if the workspace at `path` cannot show the commit `new`. No switch and no fetch made a
/// stand-in for such a commit, so git would write its files in the layout of the monorepo.
/// shortcut: the commits under `new` are not judged, because history that `git subtree` merges in
/// has commits that no workspace shows. Upgrade if a `git rebase --onto` such a commit bites.
fn refuse_not_shown(repo: &Repo, new: ObjectId, path: &str) -> Result<()> {
    if !repo.can_show(new)? {
        bail!(
            "{} cannot be shown in the workspace `/{path}`\n  stop the workspace with `git ws stop` to use it",
            new.to_hex_with_len(8)
        );
    }

    Ok(())
}

/// The error for a command that would lose the part of `commit` that the workspace does not show.
fn half_shown(commit: ObjectId, path: &str) -> anyhow::Error {
    let short = commit.to_hex_with_len(8);

    // Without the flag git shows the stand-in, which only has the files of the workspace.
    anyhow!(
        "{short} changes files outside of the workspace `/{path}`\n  switch to a workspace which shows all the files, or stop the workspace with `git ws stop`\n  to see the files: git --no-replace-objects show --stat {short}"
    )
}

/// Runs before git moves refs, with the moves as git gives them to the reference-transaction hook
/// in its `prepared` phase. A failure here cancels the moves. Git has no hook for a reset, so this
/// is the only place that can stop one. A branch is kept from leaving a commit behind that changes
/// files the workspace does not show, as a `git reset` and a `git commit --amend` do. It is also
/// kept from moving onto a commit that the workspace cannot show.
/// shortcut: only branches are judged, so a reset without a branch checked out is not stopped.
/// Upgrade by judging the move of `HEAD` too.
pub fn branch_moves(dir: &str) -> Result<()> {
    let mut repo = Repo::from_client_hook(dir)?;

    let Some(path) = repo.workspace_path() else {
        return Ok(());
    };

    let mut moves = String::new();

    std::io::stdin().read_to_string(&mut moves)?;

    for line in moves.lines() {
        let mut words = line.split(' ');
        let old = words.next().context("a ref moves without its old commit")?;
        let new = words.next().context("a ref moves without its new commit")?;

        let Some(branch) = words
            .next()
            .and_then(|name| name.strip_prefix("refs/heads/"))
        else {
            continue;
        };

        let new = parse_id(new)?;

        // Git gives zeros for the old commit of a move that does not check it.
        let old = match parse_id(old)? {
            old if old.is_null() => repo.find_ref(&format!("refs/heads/{branch}"))?,
            old => Some(old),
        };

        // A branch that is made or deleted leaves no commit behind. The post-checkout hook judges
        // a new branch when it is checked out.
        let Some(old) = old.filter(|_| !new.is_null()) else {
            continue;
        };

        refuse_not_shown(&repo, new, &path)?;
        refuse_half_shown(&mut repo, old, &[new], &path)?;
    }

    Ok(())
}

/// Runs before a `git rebase`, with the upstream that git gives the pre-rebase hook and the branch
/// if one was named. The branch move at the end of the rebase would be refused too, but only
/// after all the work of the rebase.
pub fn pre_rebase(dir: &str, upstream: &str, branch: Option<&str>) -> Result<()> {
    let mut repo = Repo::from_client_hook(dir)?;

    let Some(path) = repo.workspace_path() else {
        return Ok(());
    };

    let resolve = |name: &str| repo.git.rev_parse_single(name).ok().map(|id| id.detach());
    let head = branch
        .and_then(resolve)
        .unwrap_or(repo.git.head_id()?.detach());

    // `git rebase --root` gives no commit here, and then every commit is made again.
    let kept: Vec<ObjectId> = resolve(upstream).into_iter().collect();

    // shortcut: git does not give the commit of `--onto` to this hook, so it is not judged.
    if let Some(onto) = kept.first() {
        refuse_not_shown(&repo, *onto, &path)?;
    }

    // Git makes no commit again when the branch is built on the upstream already.
    // shortcut: `--force-rebase` and `-i` make them again anyway, and are only stopped at the end,
    // when the branch moves.
    if !kept.is_empty() && repo.ahead(&kept, &[head])?.is_empty() {
        return Ok(());
    }

    refuse_half_shown(&mut repo, head, &kept, &path)
}

/// Runs before the commit of a `git cherry-pick` or a `git revert`, with the file of its message.
/// Both only act on what the workspace shows of a commit. One that changes other files too is
/// refused, because the copy or the revert would be of a part of it without saying so.
/// shortcut: git runs no hook with `--no-commit`, so that is not stopped.
pub fn prepare_commit_msg(dir: &str, message: &str) -> Result<()> {
    let mut repo = Repo::from_client_hook(dir)?;

    let Some(path) = repo.workspace_path() else {
        return Ok(());
    };

    // A rebase picks the commits of the branch itself, which the pre-rebase hook judged.
    let rebasing = ["rebase-merge", "rebase-apply"]
        .iter()
        .any(|name| Path::new(dir).join(name).exists());

    if rebasing {
        return Ok(());
    }

    // A cherry-pick names its commit in CHERRY_PICK_HEAD. Git keeps no such file for a single
    // revert, so that commit is read from the message that git wrote.
    let source = match std::fs::read_to_string(Path::new(dir).join("CHERRY_PICK_HEAD")) {
        Ok(picked) => picked,
        Err(_) => std::fs::read_to_string(message)?
            .lines()
            .find_map(|line| line.strip_prefix("This reverts commit "))
            .context("the hook ran without a cherry-pick or a revert")?
            .to_string(),
    };

    let hex: String = source.chars().take_while(char::is_ascii_hexdigit).collect();
    let source = parse_id(&hex)?;

    // A commit made in the workspace only has the files that the workspace shows.
    if unpushed(&repo, source, &[])?.last() == Some(&(source, false)) {
        return Ok(());
    }

    match changes_outside(&mut repo, [source], &path)? {
        Some(commit) => Err(half_shown(commit, &path)),
        None => Ok(()),
    }
}
