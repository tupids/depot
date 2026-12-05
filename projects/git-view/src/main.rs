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

// The released binary links musl statically, and musl's own allocator is slow.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Shows one project of a monorepo as a repository of its own.
///
/// Plain `git pull` and `git push` work in a view, and every commit keeps its monorepo hash.
#[derive(Parser)]
#[command(name = "git view", bin_name = "git view")]
pub struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Make a view of one project of a monorepo
    Clone(clone::Args),

    /// Show another project of the monorepo here
    Switch {
        /// Project folder in the monorepo
        path: String,
    },

    /// Show the whole monorepo here
    Stop,

    /// Print the project of this view and its mappings
    Show,

    /// Lay the view out by an edited view.toml
    Refresh,

    /// Fetch older history or tags from the monorepo
    Fetch(commands::fetch::Args),

    /// Write the hooks and settings again, after moving the view or this program
    Install,

    /// Turn a plain clone of the monorepo into a view
    Enable {
        /// Do not ask first
        #[arg(short, long)]
        yes: bool,
    },

    /// Turn this view back into a plain clone
    Disable {
        /// Do not ask first
        #[arg(short, long)]
        yes: bool,
    },

    /// Print the manual page
    #[command(hide = true)]
    Man,

    /// Commands that git and the hooks of a view run
    #[command(subcommand, hide = true)]
    GitHook(Hook),
}

#[derive(Subcommand)]
enum Hook {
    /// Answers `git fetch origin`
    UploadPack { dir: String },

    /// Answers `git push origin`
    ReceivePack { dir: String },

    /// Turns the pushed commits into monorepo commits and pushes those
    PreReceive { dir: String },

    /// Prepares the pushed commits for the view
    PostReceive { dir: String },

    /// Moves the branch onto the commits a push made
    Settle { dir: String },

    /// The post-checkout hook
    PostCheckout { dir: String, new: String },

    /// The post-merge and post-rewrite hooks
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
