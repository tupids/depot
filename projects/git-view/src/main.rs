//! Views of one project of a monorepo, as a git command.

#![forbid(unsafe_code)]

mod cancel;
mod carry;
mod commands;
mod fetch;
mod layout;
mod options;
mod push;
mod repo;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use crate::commands::{checkout, clone, man, setup, switch};
use crate::repo::{Repo, view_dir};

/// Views of one project of a monorepo.
///
/// A view shows the project in the layout its view.toml describes, on the monorepo's own commits.
/// Every monorepo commit gets a local stand-in: the same commit with the files where the view shows
/// them. Git shows the stand-in wherever it reads the commit (`git replace`). So `git log` has the
/// real monorepo hashes, there is no extra commit in the history, and amend, rebase, reset and merge
/// work as in any repo.
///
/// Plain `git pull` and `git push` work in a view. A push turns your commits into monorepo commits
/// and moves the branch onto them. After changing pushed commits, publish with
/// `git push --force-with-lease`.
///
/// Put this program on your PATH under the name git-view.
#[derive(Parser)]
#[command(name = "git view", bin_name = "git view", about)]
pub struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Make a view of one project of a monorepo. Every branch is fetched with its whole
    /// history, and only the files of the view are downloaded
    Clone(clone::Args),

    /// Show another project of the monorepo here. Commits, changes and untracked files come
    /// along. A switch that fails leaves everything as it was
    Switch {
        /// Project folder inside the monorepo, the one holding view.toml
        path: String,
    },

    /// Show the whole monorepo here, with every file at its place in the monorepo
    Stop,

    /// Show the project of this view and where each of its folders comes from
    Show,

    /// Make the files match view.toml again, after editing it
    Refresh,

    /// Fetch from the monorepo, as `git fetch` does, with the options that it cannot pass on.
    /// Use it to fetch older history into a view made with --fetch-depth or --since
    Fetch(commands::fetch::Args),

    /// Write this view's hooks and settings again, after moving this program
    Install,

    /// Make a view of the plain `git clone` of a monorepo that you are in. It shows the whole
    /// monorepo until `git view switch`. The remote origin becomes remote-origin, and hooks
    /// and settings are added
    Enable {
        /// Do not ask before changing the clone
        #[arg(short, long)]
        yes: bool,
    },

    /// Make a plain `git clone` of this view again. It shows the whole monorepo, origin is
    /// the monorepo again, and the hooks and settings of the view are removed
    Disable {
        /// Do not ask before changing the clone
        #[arg(short, long)]
        yes: bool,
    },

    /// Print the manual page. Git answers `git view --help` with `man git-view`
    #[command(hide = true)]
    Man,

    /// The commands that git and the hooks of a view run. Each gets the git directory of the view
    #[command(subcommand, hide = true)]
    GitHook(Hook),
}

#[derive(Subcommand)]
enum Hook {
    /// Answers `git fetch origin`: fetches the monorepo, then serves its commits
    UploadPack { dir: String },

    /// Answers `git push origin`, with the two hooks below in charge
    ReceivePack { dir: String },

    /// Turns the pushed commits into monorepo commits and pushes those
    PreReceive { dir: String },

    /// Prepares the pushed commits for the view
    PostReceive { dir: String },

    /// The reference-transaction hook: moves the branch onto the commits a push made
    Settle { dir: String },

    /// The post-checkout hook, with the commit that is now checked out
    PostCheckout { dir: String, new: String },

    /// The post-merge and post-rewrite hooks: lays the view out by a view.toml they brought
    Follow { dir: String },
}

fn run(action: Action) -> Result<()> {
    match action {
        Action::Clone(args) => clone::clone(args),
        Action::Switch { path } => {
            let path = layout::relative(&path)
                .context("the project must be a relative folder inside the monorepo")?;

            switch::switch(Some(path), None)
        }
        Action::Stop => switch::switch(None, None),
        Action::Show => switch::show(),
        Action::Refresh => switch::refresh(),
        Action::Fetch(args) => commands::fetch::fetch(args),
        Action::Install => setup::install(&mut Repo::new(&view_dir()?)?),
        Action::Enable { yes } => setup::enable(yes),
        Action::Disable { yes } => setup::disable(yes),
        Action::Man => {
            print!("{}", man::man_page());

            Ok(())
        }
        Action::GitHook(Hook::UploadPack { dir }) => fetch::upload_pack(&dir),
        Action::GitHook(Hook::ReceivePack { dir }) => push::receive_pack(&dir),
        Action::GitHook(Hook::PreReceive { dir }) => push::pre_receive(&dir),
        Action::GitHook(Hook::PostReceive { dir }) => push::post_receive(&dir),
        Action::GitHook(Hook::Settle { dir }) => push::settle(&dir),
        Action::GitHook(Hook::PostCheckout { dir, new }) => checkout::post_checkout(&dir, &new),
        Action::GitHook(Hook::Follow { dir }) => switch::follow(&dir),
    }
}

fn main() {
    if let Err(error) = run(Cli::parse().command) {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}
