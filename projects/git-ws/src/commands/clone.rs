use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use anyhow::{Context, Result, anyhow, bail};

use crate::cancel;
use crate::commands::setup::{adopt, install};
use crate::fetch::{fetch_mono, set_cut};
use crate::layout::{join, project, stored};
use crate::options::{Cut, Passed};
use crate::repo::{LAYOUT, REMOTE, Repo, git_command, run, step, worktree};

/// The URL that git takes for a folder on this machine.
fn file_url(path: &str) -> Result<String> {
    let path = std::fs::canonicalize(path)?;
    let path = path
        .to_str()
        .context("the path of the monorepo is not UTF-8")?;
    let mut url = "file://".to_string();

    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }

    Ok(url)
}

/// Clones the monorepo without a checkout, as the remote REMOTE, and checks the project's
/// .workspace.toml.
fn clone_mono(
    source: &str,
    branch: Option<&str>,
    single_branch: bool,
    shallow: bool,
    passed: &[String],
    path: &str,
    out: &str,
) -> Result<()> {
    let mut command = git_command();

    command.args(["clone", "--no-checkout", "--origin", REMOTE]);
    command.args(passed);

    // Git ignores --filter for a local path and prints a warning, so it is only passed for a
    // URL.
    if !Path::new(source).is_dir() {
        command.arg("--filter=blob:none");
    }

    // Git takes a single branch with --depth unless it is told otherwise.
    command.arg(if single_branch {
        "--single-branch"
    } else {
        "--no-single-branch"
    });

    if let Some(branch) = branch {
        command.args(["--branch", branch]);
    }

    // The clone only takes the tip of each branch. fetch_mono brings the history down to the
    // cut.
    if shallow {
        command.arg("--depth=1");
    }

    command.args([source, out]);
    run(command)?;

    let repo = Repo::new(&format!("{out}/.git"))?;

    adopt(&repo, REMOTE)?;

    let head = repo.git.head_id()?.detach();

    repo.check_project(head, path)?;

    let toml = repo
        .entry(head, &join(path, ".workspace.toml"))?
        .with_context(|| format!("/{path} has no .workspace.toml in the monorepo"))?;

    std::fs::write(format!("{out}/.git/{LAYOUT}"), repo.read_blob(toml.oid)?)?;

    Ok(())
}

/// The folder that `git clone` makes for the monorepo at `source`.
fn repo_name(source: &str) -> &str {
    let name = source.trim_end_matches('/');
    let name = name.strip_suffix("/.git").unwrap_or(name);
    let name = name.rsplit(['/', ':']).next().unwrap_or(name);

    name.strip_suffix(".git").unwrap_or(name)
}

#[derive(clap::Args)]
pub struct Args {
    /// Branch to check out
    #[arg(short, long)]
    branch: Option<String>,

    /// Fetch only the branch that is checked out
    #[arg(long)]
    single_branch: bool,

    #[command(flatten)]
    cut: Cut,

    #[command(flatten)]
    passed: Passed<false>,

    /// Path or URL of the monorepo, then a colon and the project folder in it
    #[arg(value_name = "REPO:PROJECT")]
    repo: String,

    /// Folder to create the workspace in
    dir: Option<PathBuf>,
}

pub fn clone(args: Args) -> Result<()> {
    // The last colon is the one before the project. A URL has its own before that.
    let (source, path) = args
        .repo
        .rsplit_once(':')
        .and_then(|(source, path)| Some(source).zip(project(path)))
        .context("name a project folder after the monorepo, as in <repo>:projects/b")?;

    let name = repo_name(source);

    // The clone's config and hooks store this path, so it must not depend on the cwd.
    let out = std::path::absolute(args.dir.clone().unwrap_or_else(|| PathBuf::from(name)))?;
    let existed = out.exists();
    let empty = out.read_dir().is_ok_and(|mut files| files.next().is_none());
    let out = out
        .to_str()
        .context("the folder of the workspace must have a UTF-8 path")?
        .trim_end_matches('/')
        .to_string();

    // `git clone` refuses this too. It is checked here, because a clone that fails removes
    // its folder.
    if existed && !empty {
        bail!("{out} already exists and is not an empty folder");
    }

    let cancelled = cancel::catch()?;
    let made = make_workspace(&args, source, &path, &out);
    let cancelled = cancelled.load(Ordering::Relaxed);

    if made.is_ok() && !cancelled {
        println!("open {out}");

        return Ok(());
    }

    let failure = match made {
        Err(error) if !cancelled => error,
        _ => anyhow!("cancelled"),
    };

    // A workspace that is only half made would look like one that works.
    std::fs::remove_dir_all(&out).ok();

    if Path::new(&out).exists() {
        return Err(failure.context(format!(
            "{out} is half made and could not be removed. Remove it by hand"
        )));
    }

    if existed {
        std::fs::create_dir(&out).ok();
    }

    Err(failure)
}

fn make_workspace(args: &Args, source: &str, path: &str, out: &str) -> Result<()> {
    let cut = &args.cut;
    let dir = format!("{out}/.git");

    // Git ignores --depth for a local path, and takes it for the same repo as a file URL.
    let source = if cut.is_set() && Path::new(source).is_dir() {
        file_url(source)?
    } else {
        source.to_string()
    };

    clone_mono(
        &source,
        args.branch.as_deref(),
        args.single_branch,
        cut.is_set(),
        &args.passed.0,
        path,
        out,
    )?;

    let mut repo = Repo::new(&dir)?;
    let head = repo
        .git
        .head_name()?
        .context("the monorepo has no branch checked out")?;
    let branch = head.shorten().to_string();
    let upstream = format!("branch.{branch}");

    repo.set_config(&[
        ("ws.path", stored(Some(path))),
        ("ws.branch", &branch),
        ("ws.replace", "true"),
    ])?;

    if cut.is_set() {
        set_cut(&mut repo, cut.since.as_deref(), cut.depth)?;
        fetch_mono(&repo, true, &[])?;
    }

    repo.set_config(&[
        ("remote.origin.url", &dir),
        ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
        (&format!("{upstream}.remote"), "origin"),
        (
            &format!("{upstream}.merge"),
            &format!("refs/heads/{branch}"),
        ),
    ])?;

    install(&mut repo)?;
    step(&format!(
        "reading the history and preparing the commits that contain /{path}"
    ));

    let mut fetch = git_command();

    // Git would start tidying the new objects in the background after this fetch, and a
    // cancelled clone could not remove its folder while that runs. Git hands the settings on
    // to the fetch from the monorepo that this one starts.
    fetch.args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"]);
    fetch.args(["-C", out, "fetch", "-q", "origin"]);
    run(fetch)?;
    step(&format!("checking out /{path} on {branch}"));
    worktree(out, &["reset", "-q", "--hard"])?;

    Ok(())
}
