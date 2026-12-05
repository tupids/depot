use std::collections::HashSet;
use std::path::Path;

use anyhow::{Result, bail};

use crate::fetch::{copy_offer, fetch_mono, offer, project, set_cut, unshallow};
use crate::options::{Cut, Passed};
use crate::repo::{Repo, parse_id, workspace_dir};

#[derive(clap::Args)]
pub struct Args {
    #[command(flatten)]
    cut: Cut,

    /// Fetch all the history
    #[arg(long, conflicts_with_all = ["since", "depth"])]
    unshallow: bool,

    #[command(flatten)]
    passed: Passed<true>,
}

/// Fetches from the monorepo and brings the workspace up to date with it, as `git fetch` does. The
/// options are for what plain `git fetch` cannot pass on, because origin is the workspace itself.
pub fn fetch(args: Args) -> Result<()> {
    let Args {
        cut,
        unshallow: whole_history,
        passed: Passed(passed),
    } = args;

    let passed = &passed;
    let dir = workspace_dir()?;
    let mut repo = Repo::new(&dir)?;
    let shallow = std::fs::read_to_string(Path::new(&dir).join("shallow")).unwrap_or_default();
    let older = cut.is_set() || whole_history;

    if older && shallow.trim().is_empty() {
        bail!("this workspace has the full history already");
    }

    let old_cut = shallow
        .split_whitespace()
        .map(parse_id)
        .collect::<Result<HashSet<_>>>()?;

    if cut.is_set() {
        set_cut(&mut repo, cut.since.as_deref(), cut.depth)?;
    }

    let branches = fetch_mono(&repo, older, passed)?;

    if whole_history {
        unshallow(&repo, passed)?;
        repo = Repo::new(&dir)?;
    }

    // The older commits need stand-ins too, and the commits at the old cut get their parents
    // back.
    project(&mut repo, older, &old_cut)?;
    offer(&repo, &branches)?;

    copy_offer(&repo)
}
