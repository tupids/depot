//! The hooks that follow git in a workspace. The reference-transaction hook sees every move of HEAD
//! and of a branch. Before a move it refuses a commit that cannot become a commit of the monorepo,
//! and a reset, an amend, a cherry-pick or a revert that would lose the part of a commit that the
//! workspace does not show. After a move it turns the new commit into a commit of the monorepo and
//! lays the workspace out again for a new .workspace.toml. The post-checkout hook fetches a branch
//! at its first checkout and takes back one that the workspace cannot show. The pre-rebase hook
//! refuses a rebase early, and the post-rewrite hook follows up the end of a rebase without a
//! branch.

use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use gix::ObjectId;

use crate::commands::switch::follow;
use crate::fetch::{fetch_mono, placeholder};
use crate::journal::half_switched;
use crate::push::{changes_outside, mono_of, settle, unpushed};
use crate::repo::{
    FETCH, HEADS, MONO, Repo, capture, delete_ref, git_command, hook_worktree, parse_id, refusal,
    report, set_ref, step, worktree,
};
use crate::worktrees;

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
        return Err(refusal(anyhow!(
            "the checkout could not be taken back:\n{}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }

    // The exit code of this hook becomes the exit code of `git checkout`.
    Err(refusal(anyhow!("the checkout was taken back")))
}

/// Runs after every `git checkout`, with the commit that is now checked out. A branch that was
/// not fetched yet is fetched here, and the checkout is taken back if it has no workspace. The
/// exit code of this hook is the exit code of `git checkout`, which the reference-transaction hook
/// cannot give, so this one stays.
pub fn post_checkout(dir: &str, new: &str) -> Result<()> {
    let dir = &hook_worktree(dir);

    if std::env::var_os(TAKING_BACK).is_some() || half_switched(dir) {
        return Ok(());
    }

    let repo = Repo::from_client_hook(dir)?;
    let new = parse_id(new)?;
    let mut branch = None;

    // With more than one worktree, a commit that git wrote without the hooks may be in the layout
    // of another view, and this one would read its files in the wrong places. Git has written the
    // files already, so the checkout is taken back.
    if worktrees::linked(&repo)?
        && unpushed(&repo, new, &[])?
            .iter()
            .any(|(_, is_mono)| !is_mono)
    {
        step(&format!(
            "{} has commits that are not commits of the monorepo yet, and may be in the layout of another worktree. Run `git ws status` in the worktree that made them",
            new.to_hex_with_len(8)
        ));

        return take_back();
    }

    for (name, tip) in repo.refs("refs/remotes/origin/")? {
        let name = name.trim_start_matches("refs/remotes/origin/");

        if tip == new && placeholder(&repo, name)? == new {
            branch = Some(name.to_string());

            break;
        }
    }

    let Some(branch) = branch else {
        // A rebase starts with a checkout, and its end is followed up by the reference-transaction
        // hook.
        if in_sequence(dir) {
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
        return Err(refusal(anyhow!(
            "{} cannot be shown in the workspace `/{path}`\n  stop the workspace with `git ws stop` to use it",
            new.to_hex_with_len(8)
        )));
    }

    Ok(())
}

/// The error for a command that would lose the part of `commit` that the workspace does not show.
fn half_shown(commit: ObjectId, path: &str) -> anyhow::Error {
    let short = commit.to_hex_with_len(8);

    // Without the flag git shows the stand-in, which only has the files of the workspace.
    refusal(anyhow!(
        "{short} changes files outside of the workspace `/{path}`\n  switch to a workspace which shows all the files, or stop the workspace with `git ws stop`\n  to see the files: git --no-replace-objects show --stat {short}"
    ))
}

/// Runs before a `git rebase`, with the upstream that git gives the pre-rebase hook and the branch
/// if one was named. The branch move at the end of the rebase would be refused too, but only
/// after all the work of the rebase.
pub fn pre_rebase(dir: &str, upstream: &str, branch: Option<&str>) -> Result<()> {
    let dir = &hook_worktree(dir);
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

/// Git's folders while a command makes one commit after another. Each commit moves HEAD or the
/// branch, and only the end of a rebase can be told apart.
const SEQUENCES: [&str; 3] = ["rebase-merge", "rebase-apply", "sequencer"];

fn in_sequence(dir: &str) -> bool {
    SEQUENCES
        .iter()
        .any(|name| Path::new(dir).join(name).exists())
}

/// One move of HEAD or of a branch, as git hands it to the reference-transaction hook. A value is
/// a commit, or `ref:<name>` for HEAD that is put on a branch.
struct Move {
    old: String,
    new: String,
    name: String,
}

impl Move {
    fn new_commit(&self) -> Option<ObjectId> {
        parse_id(&self.new).ok()
    }

    /// The old commit, or None when git did not check it, as for a new branch.
    fn old_commit(&self) -> Option<ObjectId> {
        parse_id(&self.old).ok().filter(|old| !old.is_null())
    }
}

/// The moves of HEAD and of the branches in what git gave the hook. A ref that stays where it is
/// and a branch that is deleted are left out.
fn read_moves(text: &str) -> Result<Vec<Move>> {
    let mut moves = Vec::new();

    for line in text.lines().filter(|line| !line.is_empty()) {
        let [old, new, name] = line.split(' ').collect::<Vec<_>>()[..] else {
            bail!("git moved a ref in a way that cannot be read: {line}");
        };

        let deleted = parse_id(new).is_ok_and(|new| new.is_null());

        if (name == "HEAD" || name.starts_with("refs/heads/")) && old != new && !deleted {
            moves.push(Move {
                old: old.to_string(),
                new: new.to_string(),
                name: name.to_string(),
            });
        }
    }

    Ok(moves)
}

/// Follows up the end of a rebase on HEAD without a branch. Its last move of HEAD looks like the
/// picks before it, so the reference-transaction hook cannot tell that the rebase is done. A
/// rebase on a branch ends by putting HEAD back on it, and that hook follows it up there.
pub fn rebased(dir: &str) -> Result<()> {
    let dir = &hook_worktree(dir);

    if Repo::from_client_hook(dir)?.git.head_name()?.is_some() {
        return Ok(());
    }

    follow(dir)
}

/// The reference-transaction hook. `phase` is the one git names, and stdin has the moves.
pub fn transaction(phase: &str, dir: &str) -> Result<()> {
    let dir = &hook_worktree(dir);
    let mut text = String::new();

    std::io::stdin().read_to_string(&mut text)?;

    let moves = read_moves(&text)?;

    match phase {
        "prepared" => prepared(dir, &moves),
        "committed" => committed(dir, &moves),
        _ => Ok(()),
    }
}

/// Runs before git moves HEAD or branches, and a failure cancels the moves. Git has no hook for a
/// reset, so this is the only place that can stop one.
/// - A commit that git just wrote in the view has to become a commit of the monorepo once the move
///   is done. One that cannot, such as one with a broken .workspace.toml, is refused, and that
///   commit is remembered so that the move after this one does not translate it again.
/// - A cherry-pick and a revert only act on what the view shows of a commit, so one of a commit
///   that changes other files too is refused.
/// - A branch is kept from leaving a commit behind that changes files the view does not show, as
///   a `git reset` and a `git commit --amend` would, and from moving onto a commit that the view
///   cannot show.
///
/// shortcut: only branches are kept from leaving commits behind, so a reset without a branch is
/// not stopped. Upgrade by judging the moves of HEAD the same way.
fn prepared(dir: &str, moves: &[Move]) -> Result<()> {
    // The stand-ins and the layout may not belong together until `git ws repair` runs.
    if !moves.is_empty() && half_switched(dir) {
        return Err(refusal(anyhow!(
            "a `git ws switch` did not finish here, so git does not move {}. Run `git ws repair`",
            moves[0].name
        )));
    }

    let mut repo = Repo::from_client_hook(dir)?;

    let Some(path) = repo.workspace_path() else {
        return Ok(());
    };

    // A rebase picks the commits of the branch itself, which the pre-rebase hook judged.
    let rebasing = ["rebase-merge", "rebase-apply"]
        .iter()
        .any(|name| Path::new(dir).join(name).exists());

    for change in moves {
        let Some(new) = change.new_commit() else {
            continue;
        };

        let old = change.old_commit();
        let short = new.to_hex_with_len(8);

        // Git gives no old commit for a checkout and for a new branch, which write no commit.
        if old.is_some()
            && unpushed(&repo, new, &[])?
                .iter()
                .any(|(_, is_mono)| !is_mono)
        {
            mono_of(&mut repo, new, Some(&path)).with_context(|| {
                format!("{short} cannot become a commit of the monorepo, so git does not move {} onto it", change.name)
            })?;
        }

        if !rebasing
            && let Some(source) = picked_from(&repo, dir, old, new)?
            && unpushed(&repo, source, &[])?.last() != Some(&(source, false))
            && let Some(commit) = changes_outside(&mut repo, [source], &path)?
        {
            return Err(half_shown(commit, &path));
        }

        if !change.name.starts_with("refs/heads/") {
            continue;
        }

        // A branch that is made leaves no commit behind. The checkout judges it when it is
        // checked out.
        let Some(old) = old.or(repo.find_ref(&change.name)?) else {
            continue;
        };

        refuse_not_shown(&repo, new, &path)?;
        refuse_half_shown(&mut repo, old, &[new], &path)?;
    }

    Ok(())
}

/// The commit that a cherry-pick or a revert copied or reverted into `new`, when git just made
/// `new` on top of `old` that way.
fn picked_from(
    repo: &Repo,
    dir: &str,
    old: Option<ObjectId>,
    new: ObjectId,
) -> Result<Option<ObjectId>> {
    if repo.parents_of(new)?.first().copied() != old {
        return Ok(None);
    }

    let named = ["CHERRY_PICK_HEAD", "REVERT_HEAD"]
        .iter()
        .find_map(|name| std::fs::read_to_string(Path::new(dir).join(name)).ok());

    // Git keeps no such file for a single revert, so that commit is read from its message.
    let source = match named {
        Some(named) => named,
        None => {
            let found = repo.git.find_commit(new)?;
            let message = found.message_raw()?.to_string();

            match message
                .lines()
                .find_map(|line| line.strip_prefix("This reverts commit "))
            {
                Some(reverted) => reverted.to_string(),
                None => return Ok(None),
            }
        }
    };

    let hex: String = source.chars().take_while(char::is_ascii_hexdigit).collect();

    Ok(Some(parse_id(&hex)?))
}

/// Runs after git moved HEAD or branches. A push waiting to be settled is settled. While a rebase,
/// a cherry-pick or a revert makes one commit after another, nothing is done, because git read the
/// stand-ins once when it started and would not see new ones. A rebase ends by putting HEAD back on
/// the branch, and that is followed up. A checkout and a new branch are left alone, and the
/// post-checkout hook follows up a checkout. Otherwise the commit is turned into a commit of the
/// monorepo, the workspace is laid out again if the move brought another .workspace.toml, and the op
/// log gets an entry.
fn committed(dir: &str, moves: &[Move]) -> Result<()> {
    let repo = Repo::from_client_hook(dir)?;

    if Path::new(&repo.common).join("ws-settle").exists() {
        settle(dir)?;
    }

    if moves.is_empty() || std::env::var_os(TAKING_BACK).is_some() {
        return Ok(());
    }

    // `git worktree add` puts the HEAD of the new worktree on its commit from here, before it
    // checks out its files, and git gives no old commit for it. So does a checkout.
    let new_head = moves
        .iter()
        .any(|change| change.name == "HEAD" && change.old_commit().is_none());

    if new_head && let Err(error) = worktrees::adopt(&repo) {
        report(&error.context("the new worktree does not get the view of this one"));
    }

    let attached = moves
        .iter()
        .any(|change| change.name == "HEAD" && change.new.starts_with("ref:"));

    // Git gives no old commit for a checkout and for a new branch, which write no commit.
    let moved_on = moves.iter().any(|change| change.old_commit().is_some());
    let wanted = if in_sequence(dir) { attached } else { moved_on };

    if !wanted {
        return Ok(());
    }

    follow(dir)
}
