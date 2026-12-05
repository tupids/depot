//! Turning a push from the view into a push to the monorepo.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;

use anyhow::{Context, Result, bail};
use gix::ObjectId;

use crate::fetch::project;
use crate::layout::parse_mappings;
use crate::repo::{HEADS, MONO, NAMESPACE, Repo, capture, git_command, parse_id, set_ref};

/// The notes that say which monorepo commit a rewritten commit was.
pub const CARRIED: &str = "refs/notes/view";

/// Hands a push to git, with the hooks of the view in charge.
pub fn receive_pack(dir: &str) -> Result<()> {
    let mut serve = git_command();

    // A hooks path from the user's global config would skip pre-receive and accept every push
    // without sending it to the monorepo.
    serve.args(["-c", &format!("core.hooksPath={dir}/view-hooks")]);

    // The push updates refs/namespaces/view/refs/heads/<branch>, never the checked out branch,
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

/// The monorepo commit that each commit pushed from the view became. A later line of the file
/// replaces an earlier one.
pub fn read_map(dir: &str) -> Result<HashMap<ObjectId, ObjectId>> {
    let Ok(lines) = std::fs::read_to_string(Path::new(dir).join("view-map")) else {
        return Ok(HashMap::new());
    };

    let mut landed = HashMap::new();

    for line in lines.lines() {
        let (pushed, mono) = line
            .split_once(' ')
            .context("view-map has a line without two commits")?;

        landed.insert(parse_id(pushed)?, parse_id(mono)?);
    }

    Ok(landed)
}

/// The monorepo commits that each commit was before it was rewritten in the view. `git view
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
    let file = Path::new(dir).join("view-settle");
    let lines = std::fs::read_to_string(&file)?;
    let mut waiting = String::new();

    // Removed first, so that a second run of this hook finds nothing to do.
    std::fs::remove_file(&file)?;

    for line in lines.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();

        let [branch, pushed, mono] = fields[..] else {
            bail!("view-settle has a line that cannot be read: {line}");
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

/// True if the monorepo commit `commit` only changes files that the view shows.
fn inside(repo: &mut Repo, commit: ObjectId, path: &str) -> Result<bool> {
    let Some(parent) = repo.parents_of(commit)?.first().copied() else {
        return Ok(false);
    };

    let Some(tree) = repo.view_tree(commit, path)? else {
        return Ok(false);
    };

    if repo.entry(parent, path)?.is_none() {
        return Ok(false);
    }

    Ok(repo.mono_tree(tree, parent, path)? == Some(repo.tree_of(commit)?))
}

/// Merges two commits or trees of the monorepo, the way git would in a full checkout. Returns
/// the merged tree and the first file with a conflict outside the view. A conflict in a file
/// of the view does not count, because the view's own files replace it.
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

    // Without a project nothing is replaced afterwards, and every conflict counts.
    let (path, mappings) = match path {
        Some(path) => (path, repo.layout()),
        None => ("", Default::default()),
    };

    for name in names {
        let shown = std::iter::once(path)
            .chain(mappings.iter().map(|(_, value)| value.as_str()))
            .filter(|folder| !folder.is_empty());
        let within = |folder: &str| {
            name == folder.as_bytes()
                || name
                    .strip_prefix(folder.as_bytes())
                    .is_some_and(|rest| rest.starts_with(b"/"))
        };

        if !shown.into_iter().any(within) {
            return Ok((tree, Some(String::from_utf8_lossy(name).to_string())));
        }
    }

    Ok((tree, None))
}

/// The monorepo commit or tree that gives `commit` its files outside the view.
fn outside(repo: &mut Repo, commit: ObjectId, bases: &[ObjectId], path: &str) -> Result<ObjectId> {
    let short = commit.to_hex_with_len(8);

    let sides = match bases {
        [base] => return Ok(*base),
        [ours, theirs] => [*ours, *theirs],
        _ => bail!("{short} merges more than two branches of the view. Merge them one at a time"),
    };

    // The view only holds the merged project. The rest of the monorepo is merged here.
    let (tree, conflict) = merge(repo, None, sides, Some(path))?;

    if let Some(name) = conflict {
        bail!(
            "{short} merges two branches that both changed {name}, outside this view. Do that merge in the monorepo"
        );
    }

    Ok(tree)
}

/// `rest` with the change of the monorepo commit `was` merged in. `commit` is what a rebase or
/// an amend in this view made of `was`, and it only has the part of the change that this view
/// shows.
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
            "{} was made in another view and changes {name}, which the commits below it now change too. Go back with `git reset --hard {}`, switch to the view that shows {name}, and rebase there",
            commit.to_hex_with_len(8),
            was.to_hex_with_len(8)
        );
    }

    Ok(tree)
}

/// Checks a pushed commit that changes the mappings in view.toml. `before` is the monorepo
/// commit or tree below it and `after` is its tree in the monorepo. A branch with a view.toml
/// that maps a missing path could not be pulled by anyone.
fn check_new_mappings(repo: &Repo, before: ObjectId, after: ObjectId, path: &str) -> Result<()> {
    let toml_path = format!("{path}/view.toml");
    let old = repo.entry(before, &toml_path)?;
    let new = repo.entry(after, &toml_path)?;

    // A view.toml that is removed fails the check that the commit maps back.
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

    repo.check_view_toml(after, &text)
}

/// Each commit with the monorepo commit it became.
type Landed = Vec<(ObjectId, ObjectId)>;

/// Turns the commits of `new` that the monorepo does not have into monorepo commits. Returns
/// the monorepo commit for `new`, and each commit with what it became, parents first. There is
/// no monorepo commit for `new` if it is not built on a commit of the view. Its commits are
/// then from before the project existed, or from history outside the monorepo.
pub fn to_mono(
    repo: &mut Repo,
    new: ObjectId,
    path: Option<&str>,
) -> Result<(Option<ObjectId>, Landed)> {
    let landed = read_map(&repo.dir)?;
    let carried = read_carried(repo)?;
    let mono_tips: Vec<ObjectId> = repo.refs(MONO)?.into_iter().map(|(_, id)| id).collect();
    let commits = repo.ahead(&[new], &mono_tips)?;
    let pushed: HashSet<ObjectId> = commits.iter().map(|(commit, _)| *commit).collect();
    let mut known: HashMap<ObjectId, ObjectId> = HashMap::new();
    let mut pairs = Vec::new();

    for (commit, parents) in &commits {
        let commit = *commit;
        let short = commit.to_hex_with_len(8);
        let stands_in = repo.find_ref(&format!("refs/replace/{commit}"))?.is_some();

        // `git view switch` notes each commit it brings along with the commit itself. One from
        // before the project existed has no stand-in, and only the note tells it from a commit
        // made in the view.
        let brought = carried
            .get(&commit)
            .is_some_and(|was| was.contains(&commit));

        // A commit goes to the monorepo as it is when it was made while the whole monorepo
        // was shown, or when `git view switch` left it as a monorepo commit.
        let Some(path) = path.filter(|_| !stands_in && !brought) else {
            known.insert(commit, commit);
            pairs.push((commit, commit));

            continue;
        };

        let mut bases = Vec::new();

        // A parent in the view's layout stands for a monorepo commit. Any other parent is
        // history merged in from outside, as git subtree does.
        for parent in parents {
            let base = match known.get(parent) {
                Some(base) => Some(*base),
                None if !pushed.contains(parent)
                    && repo.find_ref(&format!("refs/replace/{parent}"))?.is_some() =>
                {
                    Some(*parent)
                }
                None => None,
            };

            bases.push(base);
        }

        if bases.first().copied().flatten().is_none() {
            if bases.iter().any(Option::is_some) {
                bail!(
                    "{short} merges the view into other history. Merge the other history into the view instead"
                );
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
                    .context("the push would leave the monorepo empty")?;

                check_new_mappings(repo, rest, tree, path)
                    .with_context(|| format!("{short} cannot be pushed"))?;

                let mono = if repo.is_signed(commit)? {
                    repo.resign(commit, tree, &links)?
                } else {
                    repo.rewrite(commit, tree, &links)?
                };

                if repo.view_tree(mono, path)? != Some(repo.tree_of(commit)?) {
                    bail!(
                        "{short} does not map back to the monorepo cleanly. Do not change the same file through two mapped paths, and keep view.toml."
                    );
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
    let mut repo = Repo::new(dir)?;
    let path = repo.view_path();
    let url = repo.mono_url()?;

    for (old, new, name) in pushed_refs()? {
        if !name.starts_with("refs/heads/") || new.is_null() {
            bail!("{name}: only branch updates can be pushed through the view");
        }

        let (target, pairs) = to_mono(&mut repo, new, path.as_deref())?;
        let target = target.with_context(|| {
            format!("{name} is not built on a commit of the view. Use: git pull --rebase")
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

            // The view shows only its own part of a commit. Rewriting a commit from that part
            // would silently undo what the commit changed in other projects.
            for (removed, _) in repo.ahead(&[seen], &[target])? {
                // With the whole monorepo shown, nothing of a commit is hidden.
                let Some(path) = &path else {
                    break;
                };

                if !inside(&mut repo, removed, path)? {
                    bail!(
                        "{} changes files outside this view, so a push from the view cannot remove or rewrite it",
                        removed.to_hex_with_len(8)
                    );
                }
            }
        }

        // The push starts receive-pack in the monorepo, which must not write into the
        // namespace of the view.
        command.args([&url, &format!("{target}:{name}")]);
        command.env_remove("GIT_NAMESPACE");

        let output = capture(command, None)?;

        if !output.status.success() {
            bail!(
                "the monorepo rejected the push:\n{}Use: git pull --rebase",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(Path::new(dir).join("view-map"))?;

        for (commit, mono) in pairs {
            writeln!(file, "{commit} {mono}")?;
        }
    }

    Ok(())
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
    std::fs::write(Path::new(dir).join("view-settle"), lines)?;

    Ok(())
}
