//! Workspaces of one project of a monorepo, as a git command.

#![forbid(unsafe_code)]

mod cancel;
mod carry;
mod commands;
mod fetch;
mod journal;
mod layout;
mod oplog;
mod options;
mod push;
mod repo;
mod worktrees;

use std::sync::atomic::Ordering;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::commands::{checkout, clone, man, setup, switch};
use crate::repo::{Refusal, git_dir};

// The released binary links musl statically, and musl's own allocator is slow.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Shows one project of a monorepo as a repository of its own.
///
/// Plain `git pull` and `git push` work in a workspace, and every commit keeps its monorepo hash.
#[derive(Parser)]
#[command(name = "git ws", bin_name = "git ws")]
pub struct Cli {
    /// Do not ask before a command goes on
    #[arg(short, long, global = true)]
    yes: bool,

    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Make a workspace of one project of a monorepo
    Clone(clone::Args),

    /// Show another view of the monorepo here, on the commit that is checked out
    Switch {
        /// Location of a project from the top of the monorepo, / for its root, or a path that
        /// starts with ./ or ../ from the current folder, where . in a mapped folder is the
        /// project of that folder. Without one it is the view that is shown, laid out again by
        /// its edited .workspace.toml. * is the whole monorepo, the hash of a view from
        /// `git ws op log` is that view again, and - is the view that was shown before, or -N the
        /// one N changes back. A branch or commit and a colon in front, as in topic:projects/c,
        /// is what git checks out first
        #[arg(value_name = "[REV:]VIEW", allow_hyphen_values = true)]
        view: Option<String>,
    },

    /// Show the whole monorepo here, as `git ws switch '*'` does
    Stop,

    /// Print a commit of a view that another repository can take
    Materialize {
        /// The view, as `git ws switch` takes it. Without it, the view that is shown
        #[arg(long, value_name = "[REV:]VIEW", allow_hyphen_values = true)]
        from: Option<String>,

        /// Leave the history of the monorepo out, so that only the view goes along
        #[arg(long)]
        squash: bool,

        /// Go on with changed or untracked files, which the commit leaves out
        #[arg(long)]
        allow_dirty: bool,

        /// Lay the view out with .workspace.local.toml and an uncommitted .workspace.toml
        #[arg(long)]
        allow_local: bool,
    },

    /// The log of what this clone has shown, and going back to it
    #[command(subcommand)]
    Op(Op),

    /// Print the hash of the view that `git ws switch` with the same name would show
    RevParse {
        /// What `git ws switch` takes
        #[arg(value_name = "[REV:]VIEW", allow_hyphen_values = true)]
        view: String,
    },

    /// Put the clone back after a switch that was killed
    Repair,

    /// Print the project of this workspace and its mappings
    Status,

    /// Change the .workspace.toml, for the next `git ws switch`
    Edit {
        #[command(flatten)]
        target: Target,

        /// Lay the workspace out by the change right away, as `git ws switch` does
        #[arg(long = "switch", global = true)]
        switch_now: bool,

        #[command(subcommand)]
        edit: Edit,
    },

    /// Fetch older history or tags from the monorepo
    Fetch(commands::fetch::Args),

    /// Turn a plain clone of the monorepo into a workspace
    Enable,

    /// Turn this workspace back into a plain clone
    Disable,

    /// Print the manual page
    #[command(hide = true)]
    Man,

    /// Print the completions of a shell
    #[command(hide = true)]
    Completions { shell: clap_complete::Shell },

    /// Commands that git and the hooks of a workspace run
    #[command(subcommand, hide = true)]
    GitHook(Hook),
}

/// The file that an edit changes.
#[derive(clap::Args)]
struct Target {
    /// Only in this clone, in .workspace.local.toml. This is where an edit goes anyway if a
    /// tool writes .workspace.toml
    #[arg(long, global = true, conflicts_with = "shared")]
    local: bool,

    /// For everyone, in .workspace.toml
    #[arg(long, global = true)]
    shared: bool,
}

#[derive(Subcommand)]
enum Edit {
    /// Map another folder or file of the monorepo into this workspace
    Add {
        /// Path from the top of the monorepo, or one that starts with ./ from the current folder
        path: String,

        /// Where to show it, from the current folder. Without this it gets its own name
        to: Option<String>,
    },

    /// Take a mapping away, from the file that has it
    Remove {
        /// Where it shows something, from the current folder
        path: String,
    },

    /// Leave folders of the project out of this workspace
    SparseExclude {
        /// Folder from the current folder, where * and ? match inside one name
        pattern: String,

        /// Take the entry away instead, from the file that has it
        #[arg(long)]
        remove: bool,
    },
}

#[derive(Subcommand)]
enum Op {
    /// List the states that this clone has shown, the newest first
    Log {
        /// List only the newest entries
        #[arg(short = 'n', long, value_name = "N")]
        max_count: Option<usize>,

        /// How the time of an entry is written
        #[arg(long, value_name = "FORMAT", default_value = "relative")]
        date: oplog::DateFormat,

        /// Whether to use colors. Without this the `color.ui` of git decides
        #[arg(long, value_name = "WHEN")]
        color: Option<clap::ColorChoice>,

        /// Print fields with tabs between them, in a form that stays the same
        #[arg(long)]
        porcelain: bool,

        /// End each entry with a NUL instead of a line break
        #[arg(short = 'z', requires = "porcelain")]
        nul: bool,
    },

    /// Bring back the view, the commit and the branch of an entry
    Restore {
        /// @{n} as `git ws op log` lists it, or - for the entry before the newest
        #[arg(allow_hyphen_values = true)]
        entry: String,
    },

    /// Go back one state. Every further undo goes back one more
    Undo,

    /// Go forward one state after an undo
    Redo,
}

#[derive(Subcommand)]
enum Hook {
    /// Answers `git fetch origin`
    UploadPack { dir: String },

    /// Answers `git push origin`
    ReceivePack { dir: String },

    /// Turns the pushed commits into monorepo commits and pushes those
    PreReceive { dir: String },

    /// Prepares the pushed commits for the workspace
    PostReceive { dir: String },

    /// The post-checkout hook
    PostCheckout { dir: String, new: String },

    /// The reference-transaction hook, with the moves of HEAD and the branches on stdin
    Transaction { phase: String, dir: String },

    /// Refuses a rebase that would lose a part of a commit
    PreRebase {
        dir: String,
        upstream: String,
        branch: Option<String>,
    },

    /// The post-rewrite hook at the end of a rebase
    Rebased { dir: String },

    /// A hook that an earlier version of this program wrote, which writes the hooks of this one
    #[command(external_subcommand)]
    Older(Vec<String>),
}

fn run(action: Action) -> Result<()> {
    // The lock is held until the command ends.
    let _lock = match &action {
        // These give their lock up while git checks a commit out, so they take the lock
        // themselves.
        Action::Clone(_)
        | Action::Man
        | Action::Completions { .. }
        | Action::GitHook(_)
        | Action::Switch { .. }
        | Action::Stop
        | Action::Op(Op::Restore { .. } | Op::Undo | Op::Redo) => None,
        Action::Repair => Some(journal::lock()?),
        _ => {
            let lock = journal::lock()?;
            let dir = git_dir()?;

            journal::refuse_half_switched(&dir)?;

            // `enable` writes the hooks itself, and lists what it writes.
            if !matches!(action, Action::Enable) {
                switch::catch_up(&dir);
            }

            Some(lock)
        }
    };

    match action {
        Action::Clone(args) => clone::clone(args),
        Action::Switch { view } => switch::switch(view.as_deref()),
        Action::Stop => switch::switch(Some("*")),
        Action::Materialize {
            from,
            squash,
            allow_dirty,
            allow_local,
        } => switch::materialize(from.as_deref(), squash, allow_dirty, allow_local),
        Action::Op(Op::Log {
            max_count,
            date,
            color,
            porcelain,
            nul,
        }) => {
            repo::use_colors(color);

            switch::op_log(max_count, date, porcelain, nul)
        }
        Action::Op(Op::Restore { entry }) => switch::op_restore(&entry),
        Action::Op(Op::Undo) => switch::op_undo(),
        Action::Op(Op::Redo) => switch::op_redo(),
        Action::RevParse { view } => switch::rev_parse(&view),
        Action::Repair => journal::repair(),
        Action::Status => switch::status(),
        Action::Edit {
            target,
            switch_now,
            edit,
        } => {
            let Target { local, shared } = target;

            match edit {
                Edit::Add { path, to } => switch::add_mapping(&path, to.as_deref(), local, shared),
                Edit::Remove { path } => switch::remove_mapping(&path, local, shared),
                Edit::SparseExclude { pattern, remove } => {
                    switch::sparse_exclude(&pattern, remove, local, shared)
                }
            }?;

            switch::edited(switch_now)
        }
        Action::Fetch(args) => commands::fetch::fetch(args),
        Action::Enable => setup::enable(),
        Action::Disable => setup::disable(),
        Action::Man => {
            print!("{}", man::man_page());

            Ok(())
        }
        Action::Completions { shell } => {
            print!("{}", man::completions(shell));

            Ok(())
        }
        Action::GitHook(Hook::UploadPack { dir }) => fetch::upload_pack(&dir),
        Action::GitHook(Hook::ReceivePack { dir }) => push::receive_pack(&dir),
        Action::GitHook(Hook::PreReceive { dir }) => push::pre_receive(&dir),
        Action::GitHook(Hook::PostReceive { dir }) => push::post_receive(&dir),
        Action::GitHook(Hook::PostCheckout { dir, new }) => checkout::post_checkout(&dir, &new),
        Action::GitHook(Hook::Transaction { phase, dir }) => checkout::transaction(&phase, &dir),
        Action::GitHook(Hook::Rebased { dir }) => checkout::rebased(&dir),
        Action::GitHook(Hook::Older(args)) => setup::reinstall(&args),
        Action::GitHook(Hook::PreRebase {
            dir,
            upstream,
            branch,
        }) => checkout::pre_rebase(&dir, &upstream, branch.as_deref()),
    }
}

fn main() {
    // A traced run counts its time from here.
    repo::traced();

    let cli = Cli::parse();

    repo::YES.store(cli.yes, Ordering::Relaxed);

    // The exit code of these hooks decides whether git goes on.
    let in_the_way = matches!(
        cli.command,
        Action::GitHook(
            Hook::PostCheckout { .. }
                | Hook::Transaction { .. }
                | Hook::PreRebase { .. }
                | Hook::Rebased { .. }
                | Hook::Older(_)
        )
    );

    let done = run(cli.command);

    repo::trace("done");

    if let Err(error) = done {
        repo::report(&error);

        // Only a refusal stops git. After any other failure the clone is still a clone that git
        // can work in, and the next `git ws` command catches up with what git did.
        if in_the_way && error.downcast_ref::<Refusal>().is_none() {
            repo::step(
                "git ws failed, so git goes on without it. The next `git ws` command catches up",
            );

            return;
        }

        std::process::exit(1);
    }
}
