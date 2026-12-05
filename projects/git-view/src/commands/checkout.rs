//! The post-checkout hook: fetching a branch at its first checkout, and refusing one that the
//! view cannot show.

use std::path::Path;

use anyhow::{Result, bail};
use gix::ObjectId;

use crate::commands::switch::follow;
use crate::fetch::{fetch_mono, placeholder};
use crate::repo::{
    FETCH, HEADS, MONO, Repo, capture, delete_ref, git_command, parse_id, set_ref, step, worktree,
};

/// Fetches the branch `branch`, which the view only had a placeholder for, and returns its
/// tip.
fn fetch_branch(repo: &Repo, branch: &str, placeholder: ObjectId) -> Result<ObjectId> {
    let path = repo.view_path().unwrap_or_default();
    let tracking = format!("{MONO}{branch}");
    let spec = format!("+refs/heads/{branch}:{tracking}");

    // A branch that is fetched already has a placeholder when the view cannot show its tip.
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
        bail!("the view of {path} does not exist on the branch {branch}");
    }

    bail!("the monorepo has no branch {branch} any more");
}

/// Set for the checkout that takes another one back. The hook runs for it too and must not
/// judge it, or two branches that the view cannot show would send each other back forever.
const TAKING_BACK: &str = "GIT_VIEW_TAKING_BACK";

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
/// not fetched yet is fetched here, and the checkout is taken back if it has no view.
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
        // A rebase starts with a checkout. A refresh at that point would move the branch
        // while git still works on it, so it waits for the post-rewrite hook at the end.
        let rebasing = ["rebase-merge", "rebase-apply"]
            .iter()
            .any(|name| Path::new(dir).join(name).exists());

        if rebasing {
            return Ok(());
        }

        // A local branch can sit on a commit of the monorepo that does not have the project,
        // from before a switch to it. Git would check it out in the monorepo's layout. A
        // commit made in the view has no stand-in either, and has the project's view.toml.
        // shortcut: a commit that is checked out without a branch is not judged, so an old
        // commit from before the project existed can still be looked at.
        if let Some(path) = repo.view_path()
            && let Some(local) = repo.git.head_name()?
        {
            let stand_in = repo.find_ref(&format!("refs/replace/{new}"))?;

            if stand_in.is_none() && repo.entry(new, "view.toml")?.is_none() {
                eprintln!(
                    "view: the view of {path} does not exist on the branch {}. `git view stop` shows the whole monorepo",
                    local.shorten()
                );

                return take_back();
            }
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
            eprintln!("view: {error:#}");

            let back = take_back();

            if let Some(local) = local {
                worktree(".", &["branch", "-q", "-D", &local.shorten().to_string()])?;
            }

            back
        }
    }
}
