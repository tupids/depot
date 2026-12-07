//! Black-box tests: each one makes a small monorepo and runs `git ws` and plain git on it.

mod branches;
mod clone;
mod commit;
mod common;
mod enable;
mod mappings;
mod materialize;
mod pull;
mod push;
mod safety;
mod shallow;
mod ssh;
mod switch;
mod worktrees;
