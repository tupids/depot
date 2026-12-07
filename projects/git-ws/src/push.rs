//! Turning a push from the workspace into a push to the monorepo.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use gix::ObjectId;

use crate::fetch::project;
use crate::journal::refuse_half_switched;
use crate::layout::{join, parse_mappings, shown_path};
use crate::repo::{
    HEADS, MONO, NAMESPACE, Repo, capture, common_dir, git_command, git_dir, parse_id, refusal,
    set_ref,
};

/// The notes that say which monorepo commit a rewritten commit was.
pub const CARRIED: &str = "refs/notes/ws";

/// Set for the hooks of a push, with the git directory of the worktree that pushes.
const PUSHED_FROM: &str = "GIT_WS_PUSHED_FROM";

/// Hands a push to git, with the hooks of the workspace in charge.
pub fn receive_pack(dir: &str) -> Result<()> {
    let mut serve = git_command();

    // Git starts this in the folder of the push, which is in the worktree that pushes. Its view is
    // the layout of the pushed commits, and pre-receive runs in the git directory instead.
    let same = |common: &str| {
        let canonical = |path: &str| std::fs::canonicalize(path).ok();

        canonical(common).is_some() && canonical(common) == canonical(dir)
    };
    let worktree = match (git_dir(), common_dir()) {
        (Ok(worktree), Ok(common)) if same(&common) => worktree,
        _ => dir.to_string(),
    };

    refuse_half_switched(&worktree)?;
    serve.env(PUSHED_FROM, &worktree);

    // A hooks path from the user's global config would skip pre-receive and accept every push
    // without sending it to the monorepo.
    serve.args(["-c", &format!("core.hooksPath={dir}/ws-hooks")]);

    // The push updates refs/namespaces/ws/refs/heads/<branch>, never the checked out branch,
    // but receive-pack still refuses when a branch of the same name is checked out.
    serve.args([
        "-c",
        "receive.denyCurrentBranch=ignore",
        "receive-pack",
        dir,
    ]);

    serve.env("GIT_NAMESPACE", NAMESPACE);

    Err(serve.exec().into())
}

/// The monorepo commit that each commit pushed from the workspace became. A later line of the file
/// replaces an earlier one.
pub fn read_map(dir: &str) -> Result<HashMap<ObjectId, ObjectId>> {
    let Ok(lines) = std::fs::read_to_string(Path::new(dir).join("ws-map")) else {
        return Ok(HashMap::new());
    };

    let mut landed = HashMap::new();

    for line in lines.lines() {
        let (pushed, mono) = line
            .split_once(' ')
            .context("ws-map has a line without two commits")?;

        landed.insert(parse_id(pushed)?, parse_id(mono)?);
    }

    Ok(landed)
}

/// The monorepo commits that each commit was before it was rewritten in the workspace. `git ws
/// switch` writes these as git notes, and git copies a note to the commit that an amend or a
/// rebase makes.
pub fn read_carried(repo: &Repo) -> Result<HashMap<ObjectId, Vec<ObjectId>>> {
    let mut carried = HashMap::new();

    if repo.find_ref(CARRIED)?.is_none() {
        return Ok(carried);
    }

    let listing = repo.output(&["notes", "--ref", CARRIED, "list"], None)?;

    for line in String::from_utf8(listing)?.lines() {
        let (note, commit) = line
            .split_once(' ')
            .context("git listed a note that cannot be read")?;
        let text = String::from_utf8(repo.read_blob(parse_id(note)?)?)?;

        // The note of a squashed commit has the notes of all its parts.
        let was = text
            .split_whitespace()
            .map(parse_id)
            .collect::<Result<_>>()?;

        carried.insert(parse_id(commit)?, was);
    }

    Ok(carried)
}

/// The updates that git hands to a receive hook, as (old, new, ref name).
fn pushed_refs() -> Result<Vec<(ObjectId, ObjectId, String)>> {
    let mut updates = Vec::new();

    for line in std::io::stdin().lines() {
        let line = line?;
        let fields: Vec<&str> = line.split_whitespace().collect();

        let [old, new, name] = fields[..] else {
            bail!("git sent an update that cannot be read: {line}");
        };

        updates.push((parse_id(old)?, parse_id(new)?, name.to_string()));
    }

    Ok(updates)
}

/// After a push, moves origin/<branch> and the local branch from the pushed commit to the
/// monorepo commit it became.
pub fn settle(dir: &str) -> Result<()> {
    let repo = Repo::from_client_hook(dir)?;
    let file = Path::new(&repo.common).join("ws-settle");
    let lines = std::fs::read_to_string(&file)?;
    let mut waiting = String::new();

    // Removed first, so that a second run of this hook finds nothing to do.
    std::fs::remove_file(&file)?;

    for line in lines.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();

        let [branch, pushed, mono] = fields[..] else {
            bail!("ws-settle has a line that cannot be read: {line}");
        };

        let pushed = parse_id(pushed)?;
        let mono = parse_id(mono)?;
        let remote = format!("refs/remotes/origin/{branch}");

        // `git push` writes origin/<branch> as its last step. Until then there is nothing to
        // move.
        if repo.find_ref(&remote)? != Some(pushed) {
            waiting.push_str(line);
            waiting.push('\n');

            continue;
        }

        // The ref that origin offers has to move too, or the next push would not be a
        // fast-forward.
        let mut edits = vec![
            set_ref(&remote, mono, Some(pushed))?,
            set_ref(&format!("{HEADS}{branch}"), mono, Some(pushed))?,
        ];

        for (head, tip) in repo.refs("refs/heads/")? {
            let short = head.strip_prefix("refs/heads/").unwrap_or(&head);
            let upstream = repo.config(&format!("branch.{short}.merge")).filter(|_| {
                repo.config(&format!("branch.{short}.remote")).as_deref() == Some("origin")
            });

            // The stand-in of the monorepo commit has the tree of the pushed commit, so the
            // checked out files and the index stay valid.
            if tip == pushed && upstream.as_deref() == Some(&format!("refs/heads/{branch}")) {
                edits.push(set_ref(&head, mono, Some(pushed))?);
            }
        }

        repo.update_refs(edits)?;
    }

    if !waiting.is_empty() {
        std::fs::write(&file, waiting)?;
    }

    Ok(())
}

/// True if the monorepo commit `commit` only changes files that the workspace shows.
fn inside(repo: &mut Repo, commit: ObjectId, path: &str) -> Result<bool> {
    let Some(parent) = repo.parents_of(commit)?.first().copied() else {
        return Ok(false);
    };

    let Some(tree) = repo.workspace_tree(commit, path)? else {
        return Ok(false);
    };

    if repo.entry(parent, path)?.is_none() {
        return Ok(false);
    }

    Ok(repo.mono_tree(tree, parent, path)? == Some(repo.tree_of(commit)?))
}

/// Merges two commits or trees of the monorepo, the way git would in a full checkout. Returns
/// the merged tree and the first file with a conflict outside the workspace. A conflict in a file
/// of the workspace does not count, because the workspace's own files replace it.
pub fn merge(
    repo: &mut Repo,
    base: Option<ObjectId>,
    sides: [ObjectId; 2],
    path: Option<&str>,
) -> Result<(ObjectId, Option<String>)> {
    let mut command = repo.command();

    command.args([
        "merge-tree",
        "--write-tree",
        "--no-messages",
        "--name-only",
        "-z",
    ]);

    if let Some(base) = base {
        command.arg(format!("--merge-base={base}"));
    }

    command.args(sides.iter().map(ObjectId::to_string));

    let output = capture(command, None)?;

    // Git exits with 1 when the merge has conflicts, and still prints the tree.
    if !matches!(output.status.code(), Some(0 | 1)) {
        bail!(
            "could not merge the monorepo side:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let mut names = output
        .stdout
        .split(|&byte| byte == 0)
        .filter(|name| !name.is_empty());
    let tree = parse_id(std::str::from_utf8(names.next().unwrap_or_default())?)?;

    let layout = repo.layout();

    for name in names {
        let name = String::from_utf8_lossy(name);

        // Without a project nothing is replaced afterwards, and every conflict counts.
        let shown =
            path.is_some_and(|path| shown_path(Some(path), &layout, &name, false).is_some());

        if !shown {
            return Ok((tree, Some(name.to_string())));
        }
    }

    Ok((tree, None))
}

/// The monorepo commit or tree that gives `commit` its files outside the workspace.
fn outside(repo: &mut Repo, commit: ObjectId, bases: &[ObjectId], path: &str) -> Result<ObjectId> {
    let short = commit.to_hex_with_len(8);

    let sides = match bases {
        [base] => return Ok(*base),
        [ours, theirs] => [*ours, *theirs],
        _ => bail!(
            "{short} merges more than two branches of the workspace. Merge them one at a time"
        ),
    };

    // The workspace only holds the merged project. The rest of the monorepo is merged here.
    let (tree, conflict) = merge(repo, None, sides, Some(path))?;

    if let Some(name) = conflict {
        bail!(
            "{short} merges two branches that both changed {name}, outside this workspace. Do that merge in the monorepo"
        );
    }

    Ok(tree)
}

/// `rest` with the change of the monorepo commit `was` merged in. `commit` is what a rebase or an
/// amend in this workspace made of `was`, and it only has the part of the change that this
/// workspace shows.
fn carry(
    repo: &mut Repo,
    commit: ObjectId,
    rest: ObjectId,
    was: ObjectId,
    path: &str,
) -> Result<ObjectId> {
    let Some(parent) = repo.parents_of(was)?.first().copied() else {
        return Ok(rest);
    };

    let (tree, conflict) = merge(repo, Some(parent), [rest, was], Some(path))?;

    if let Some(name) = conflict {
        bail!(
            "{} was made in another workspace and changes {name}, which the commits below it now change too. Go back with `git reset --hard {}`, check out the workspace that shows {name}, and rebase there",
            commit.to_hex_with_len(8),
            was.to_hex_with_len(8)
        );
    }

    Ok(tree)
}

/// Checks a pushed commit that changes the mappings in .workspace.toml. `before` is the monorepo
/// commit or tree below it and `after` is its tree in the monorepo. A branch with a .workspace.toml
/// that maps a missing path could not be pulled by anyone.
fn check_new_mappings(repo: &Repo, before: ObjectId, after: ObjectId, path: &str) -> Result<()> {
    let toml_path = join(path, ".workspace.toml");
    let old = repo.entry(before, &toml_path)?;
    let new = repo.entry(after, &toml_path)?;

    // A .workspace.toml that is removed fails the check that the commit maps back.
    let Some((old, new)) = old.zip(new) else {
        return Ok(());
    };

    if old == new {
        return Ok(());
    }

    let text = repo.read_blob(new.oid)?;

    if parse_mappings(&repo.read_blob(old.oid)?) == parse_mappings(&text) {
        return Ok(());
    }

    repo.check_workspace_toml(after, &text)
}

/// True if `commit`, which is not pushed, is a monorepo commit that `git ws switch` brought along.
/// A commit made in the workspace is in the layout of the workspace.
pub fn brought(
    repo: &Repo,
    carried: &HashMap<ObjectId, Vec<ObjectId>>,
    commit: ObjectId,
) -> Result<bool> {
    let stands_in = repo.stand_in(commit)?.is_some();

    // `git ws switch` notes each commit it brings along with the commit itself. One from before
    // the project existed, or one that looks the same in the workspace, has no stand-in. Only the
    // note tells it from a commit made in the workspace.
    Ok(stands_in
        || carried
            .get(&commit)
            .is_some_and(|was| was.contains(&commit)))
}

/// The commits under `tip` that neither the monorepo nor the commits `kept` have, parents first.
/// Each comes with true if it is a monorepo commit, and false if it was made in the workspace and
/// is in its layout.
pub fn unpushed(repo: &Repo, tip: ObjectId, kept: &[ObjectId]) -> Result<Vec<(ObjectId, bool)>> {
    let mut hidden: Vec<ObjectId> = repo.refs(MONO)?.into_iter().map(|(_, id)| id).collect();
    let mut found = Vec::new();

    hidden.extend(kept);

    let commits = repo.ahead(&[tip], &hidden)?;

    // The notes are only read when there is a commit to tell apart.
    if commits.is_empty() {
        return Ok(found);
    }

    let carried = read_carried(repo)?;

    for (commit, _) in commits {
        found.push((commit, brought(repo, &carried, commit)?));
    }

    Ok(found)
}

/// The first of the monorepo commits `commits` that changes a file which the workspace at `path`
/// does not show. Git only sees what the workspace shows of such a commit, so a reset, an amend,
/// a rebase or a cherry-pick of it would lose the rest without a message.
pub fn changes_outside(
    repo: &mut Repo,
    commits: impl IntoIterator<Item = ObjectId>,
    path: &str,
) -> Result<Option<ObjectId>> {
    let layout = repo.layout();

    for commit in commits {
        let parents = repo.parents_of(commit)?;

        let below = match parents[..] {
            [parent] => parent,
            // A merge changes what differs from the merge that git makes by itself.
            [ours, theirs] => match merge(repo, None, [ours, theirs], Some(path))? {
                (_, Some(_)) => return Ok(Some(commit)),
                (tree, None) => tree,
            },
            // shortcut: a commit without a parent and a merge of more than two branches are not
            // judged. Upgrade when one of them loses a change this way.
            _ => continue,
        };

        let below = below.to_string();
        let commit_id = commit.to_string();
        let changed = ["diff-tree", "-r", "--name-only", "-z", &below, &commit_id];
        let listing = repo.output(&changed, None)?;

        let outside = listing
            .split(|&byte| byte == 0)
            .filter(|name| !name.is_empty())
            .map(String::from_utf8_lossy)
            .any(|name| shown_path(Some(path), &layout, &name, false).is_none());

        if outside {
            return Ok(Some(commit));
        }
    }

    Ok(None)
}

/// Each commit with the monorepo commit it became.
type Landed = Vec<(ObjectId, ObjectId)>;

/// Turns the commits of `new` that the monorepo does not have into monorepo commits. Returns
/// the monorepo commit for `new`, and each commit with what it became, parents first. There is
/// no monorepo commit for `new` if it is not built on a commit of the workspace. Its commits are
/// then from before the project existed, or from history outside the monorepo.
pub fn to_mono(
    repo: &mut Repo,
    new: ObjectId,
    path: Option<&str>,
) -> Result<(Option<ObjectId>, Landed)> {
    let landed = read_map(&repo.common)?;
    let carried = read_carried(repo)?;
    let mono_tips: Vec<ObjectId> = repo.refs(MONO)?.into_iter().map(|(_, id)| id).collect();
    let commits = repo.ahead(&[new], &mono_tips)?;
    let pushed: HashSet<ObjectId> = commits.iter().map(|(commit, _)| *commit).collect();
    let mut known: HashMap<ObjectId, ObjectId> = HashMap::new();
    let mut pairs = Vec::new();

    for (commit, parents) in &commits {
        let commit = *commit;
        let short = commit.to_hex_with_len(8);

        // A commit goes to the monorepo as it is when it was made while the whole monorepo
        // was shown, when `git ws switch` left it as a monorepo commit, or when
        // `git ws materialize` made it to publish a view.
        let as_is = brought(repo, &carried, commit)?;

        let Some(path) = path.filter(|_| !as_is) else {
            known.insert(commit, commit);
            pairs.push((commit, commit));

            continue;
        };

        let mut bases = Vec::new();

        // A parent in the workspace's layout stands for a monorepo commit. Any other parent is
        // history merged in from outside, as git subtree does.
        for parent in parents {
            let base = match known.get(parent) {
                Some(base) => Some(*base),
                None if !pushed.contains(parent) && repo.shows(*parent, path)? => Some(*parent),
                None => None,
            };

            bases.push(base);
        }

        if bases.first().copied().flatten().is_none() {
            if bases.iter().any(Option::is_some) {
                return Err(refusal(anyhow!(
                    "{short} merges the workspace into other history. Merge the other history into the workspace instead"
                )));
            }

            // Outside history goes to the monorepo as it is, so it keeps its hashes.
            continue;
        }

        let links: Vec<ObjectId> = bases
            .iter()
            .zip(parents)
            .map(|(base, parent)| base.unwrap_or(*parent))
            .collect();

        // A commit that was already pushed is reused when it sits on the same parents. It
        // is recorded again so post-receive finds it as the latest entry for this commit.
        let reused = match landed.get(&commit) {
            Some(mono) if repo.git.has_object(mono) && repo.parents_of(*mono)? == links => {
                Some(*mono)
            }
            _ => None,
        };

        let mono = match reused {
            Some(mono) => mono,
            None => {
                let present: Vec<ObjectId> = bases.iter().flatten().copied().collect();
                let mut rest = outside(repo, commit, &present, path)?;

                for was in carried.get(&commit).into_iter().flatten() {
                    rest = carry(repo, commit, rest, *was, path)?;
                }

                let tree = repo
                    .mono_tree(commit, rest, path)?
                    .ok_or_else(|| refusal(anyhow!("the push would leave the monorepo empty")))?;

                check_new_mappings(repo, rest, tree, path)
                    .with_context(|| format!("{short} cannot be pushed"))
                    .map_err(refusal)?;

                let mono = if repo.is_signed(commit)? {
                    repo.resign(commit, tree, &links)?
                } else {
                    repo.rewrite(commit, tree, &links)?
                };

                if repo.workspace_tree(mono, path)? != Some(repo.tree_of(commit)?) {
                    return Err(refusal(anyhow!(
                        "{short} does not map back to the monorepo cleanly. Do not change the same file through two mapped paths, and keep .workspace.toml."
                    )));
                }

                mono
            }
        };

        known.insert(commit, mono);
        pairs.push((commit, mono));
    }

    // A branch can also be put on a commit the monorepo already has, as after `git reset`.
    let target = match known.get(&new) {
        Some(target) => Some(*target),
        None if !pushed.contains(&new) => Some(new),
        None => None,
    };

    Ok((target, pairs))
}

/// Turns the pushed commits into monorepo commits and pushes those. Any failure rejects the
/// push.
pub fn pre_receive(dir: &str) -> Result<()> {
    let worktree = std::env::var(PUSHED_FROM).unwrap_or_else(|_| dir.to_string());
    let mut repo = Repo::new(&worktree)?;
    let path = repo.workspace_path();
    let url = repo.mono_url()?;

    for (old, new, name) in pushed_refs()? {
        if !name.starts_with("refs/heads/") || new.is_null() {
            bail!("{name}: only branch updates can be pushed through the workspace");
        }

        let (target, pairs) = to_mono(&mut repo, new, path.as_deref())?;
        let target = target.with_context(|| {
            format!("{name} is not built on a commit of the workspace. Use: git pull --rebase")
        })?;

        let mut command = repo.command();

        command.args(["push", "-q"]);

        // Git only sends an update that is not a fast-forward when the push was forced. The
        // monorepo is then overwritten, but only if it still has the commit this clone last saw.
        if !old.is_null() && !repo.git.is_ancestor(old, new)? {
            let branch = name.strip_prefix("refs/heads/").unwrap_or(&name);
            let seen = repo
                .find_ref(&format!("{MONO}{branch}"))?
                .with_context(|| {
                    format!("{branch} is not fetched from the monorepo. Run: git checkout {branch}")
                })?;

            command.arg(format!("--force-with-lease={name}:{seen}"));

            // The workspace shows only its own part of a commit. Rewriting a commit from that part
            // would silently undo what the commit changed in other projects.
            for (removed, _) in repo.ahead(&[seen], &[target])? {
                // With the whole monorepo shown, nothing of a commit is hidden.
                let Some(path) = &path else {
                    break;
                };

                if !inside(&mut repo, removed, path)? {
                    bail!(
                        "{} changes files outside this workspace, so it cannot be removed or rewritten from here",
                        removed.to_hex_with_len(8)
                    );
                }
            }
        }

        // The push starts receive-pack in the monorepo, which must not write into the
        // namespace of the workspace.
        command.args([&url, &format!("{target}:{name}")]);
        command.env_remove("GIT_NAMESPACE");

        let output = capture(command, None)?;

        if !output.status.success() {
            bail!(
                "the monorepo rejected the push:\n{}Use: git pull --rebase",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        remember(dir, &pairs)?;
    }

    Ok(())
}

/// Adds lines to the file that `read_map` reads.
fn remember(dir: &str, pairs: &[(ObjectId, ObjectId)]) -> Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(Path::new(dir).join("ws-map"))?;

    for (commit, mono) in pairs {
        writeln!(file, "{commit} {mono}")?;
    }

    Ok(())
}

/// The monorepo commit that a push would make of `tip`, for a command that only looks. The
/// commits that `to_mono` made are remembered, and the next call reuses them as a push does. A
/// signed commit is then signed once, and the answer stays the same with a key that signs
/// differently each time.
pub fn mono_of(repo: &mut Repo, tip: ObjectId, path: Option<&str>) -> Result<Option<ObjectId>> {
    let (mono, pairs) = to_mono(repo, tip, path)?;
    let landed = read_map(&repo.common)?;
    let made: Landed = pairs
        .into_iter()
        .filter(|(commit, mono)| commit != mono && landed.get(commit) != Some(mono))
        .collect();

    if !made.is_empty() {
        remember(&repo.common, &made)?;
    }

    Ok(mono)
}

/// Prepares the commits that were just made, and notes them so the client side can move onto
/// them.
pub fn post_receive(dir: &str) -> Result<()> {
    let mut repo = Repo::new(dir)?;
    let landed = read_map(dir)?;
    let mut lines = String::new();
    let mut edits = Vec::new();

    for (_, new, name) in pushed_refs()? {
        let branch = name.strip_prefix("refs/heads/").unwrap_or(&name);
        let mono = landed.get(&new).copied().unwrap_or(new);

        edits.push(set_ref(&format!("{MONO}{branch}"), mono, None)?);
        lines.push_str(&format!("{branch} {new} {mono}\n"));
    }

    repo.update_refs(edits)?;
    project(&mut repo, false, &HashSet::new())?;
    std::fs::write(Path::new(dir).join("ws-settle"), lines)?;

    Ok(())
}
