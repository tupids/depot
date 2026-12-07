//! Worktrees of a workspace, each with a view of its own.

use std::path::{Path, PathBuf};

use crate::common::{REV, Test};

impl Test {
    /// A linked worktree at `name` next to the workspace, on the new branch `branch`.
    fn add_worktree(&self, name: &str, branch: &str) -> PathBuf {
        let dir = self.tmp().join(name);

        self.git(&format!("worktree add -q -b {branch} {}", dir.display()));

        dir
    }

    /// Runs git in the worktree at `dir`, and returns what it printed.
    fn git_at(&self, dir: &Path, args: &str) -> String {
        let words: Vec<&str> = args.split_whitespace().collect();

        self.run(self.command(dir, &words), true).0
    }
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn a_new_worktree_shows_the_view_of_the_one_it_was_added_from() {
    let t = Test::two_workspaces();
    let other = t.add_worktree("other", "topic");

    assert_eq!(read(&other, "main.txt"), "b\n");
    assert_eq!(t.git_at(&other, "status --porcelain"), "");
    assert!(t.git_at(&other, "ws status").contains("/projects/b"));
    assert_eq!(t.git("status --porcelain"), "");
}

#[test]
fn each_worktree_switches_its_own_view() {
    let t = Test::two_workspaces();
    let other = t.add_worktree("other", "topic");

    t.git_at(&other, "ws switch projects/c");

    assert_eq!(read(&other, "secret.txt"), "c\n");
    assert_eq!(t.git_at(&other, "status --porcelain"), "");
    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.git("status --porcelain"), "");
    assert!(t.git("ws status").contains("/projects/b"));

    t.git("ws stop");

    assert_eq!(t.read("projects/b/main.txt"), "b\n");
    assert_eq!(read(&other, "secret.txt"), "c\n");
    assert_eq!(t.git_at(&other, "status --porcelain"), "");
    assert_eq!(t.git("status --porcelain"), "");
}

#[test]
fn a_worktree_added_from_another_view_shows_that_view() {
    let t = Test::two_workspaces();
    let other = t.add_worktree("other", "topic");

    t.git_at(&other, "ws switch projects/c");

    let third = t.tmp().join("third");

    t.git_at(
        &other,
        &format!("worktree add -q -b more {}", third.display()),
    );

    assert_eq!(read(&third, "secret.txt"), "c\n");
    assert_eq!(t.git_at(&third, "status --porcelain"), "");
}

#[test]
fn a_commit_in_one_view_is_read_in_another() {
    let t = Test::two_workspaces();
    let other = t.add_worktree("other", "topic");

    t.git_at(&other, "ws switch projects/c");
    std::fs::write(other.join("secret.txt"), "c2\n").unwrap();
    t.git_at(&other, "commit -q -a -m change");

    // The commit is a commit of the monorepo right away, and the push sends it as it is.
    assert_eq!(t.oplog_at(&other), t.git_at(&other, "rev-parse HEAD"));

    let made = t.git_at(&other, "rev-parse HEAD");

    t.git_at(&other, "push -q origin topic");
    assert_eq!(t.tip("topic"), made);
    assert_eq!(t.mono("show topic:projects/c/secret.txt"), "c2");

    // The view of projects/b does not show the file, and reads the commit all the same.
    assert_eq!(t.git("log -1 --format=%s topic"), "change");
    t.git("checkout -q --detach topic");
    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.git("status --porcelain"), "");
}

#[test]
fn a_pull_in_one_worktree_brings_commits_that_another_view_shows() {
    let t = Test::two_workspaces();
    let other = t.add_worktree("other", "topic");

    t.git_at(&other, "ws switch projects/c");
    t.git_at(&other, "branch -q --set-upstream-to origin/main");
    t.upstream("projects/c/secret.txt", "c3\n");
    t.git("pull -q");
    t.git_at(&other, "pull -q");

    assert_eq!(read(&other, "secret.txt"), "c3\n");
    assert_eq!(t.git_at(&other, "status --porcelain"), "");
}

#[test]
fn the_stand_ins_are_packed_again_once_the_other_worktrees_are_gone() {
    let t = Test::two_workspaces();
    let other = t.add_worktree("other", "topic");

    t.git_at(&other, "ws switch projects/c");
    assert!(
        t.git("for-each-ref --format=%(symref) refs/replace/")
            .contains("refs/worktree/")
    );

    t.git(&format!("worktree remove {}", other.display()));
    t.git("ws status");

    assert_eq!(
        t.git("for-each-ref --format=%(symref) refs/replace/")
            .trim(),
        ""
    );
    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.git("status --porcelain"), "");
}

impl Test {
    /// The newest rev of the op log of the worktree at `dir`.
    fn oplog_at(&self, dir: &Path) -> String {
        let log = self.git_at(dir, "ws op log --porcelain");
        let first = log.lines().next().unwrap();

        first.split('\t').nth(REV).unwrap().to_string()
    }
}

#[test]
fn a_commit_without_the_hooks_is_only_read_where_it_was_made() {
    let t = Test::two_workspaces();
    let other = t.add_worktree("other", "topic");

    t.git_at(&other, "ws switch projects/c");
    std::fs::write(other.join("secret.txt"), "c2\n").unwrap();
    t.git_at(&other, "-c core.hooksPath=/dev/null commit -q -a -m change");

    assert!(
        t.fails("checkout -q --detach topic")
            .contains("Run `git ws status` in the worktree that made them")
    );
    assert_eq!(t.git("status --porcelain"), "");

    // The worktree that made the commit turns it into a commit of the monorepo.
    t.git_at(&other, "ws status");
    t.git("checkout -q --detach topic");

    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.git("status --porcelain"), "");
}

#[test]
fn a_push_works_after_the_worktree_that_last_wrote_the_hooks_is_removed() {
    let t = Test::two_workspaces();
    let other = t.add_worktree("other", "topic");

    // The switch writes the hooks again, from the git directory of the linked worktree.
    t.git_at(&other, "ws switch projects/c");
    t.git(&format!("worktree remove {}", other.display()));
    t.write("main.txt", "b2\n");
    t.commit("change");
    t.git("push -q origin main");

    assert_eq!(t.pushed("projects/b/main.txt"), "b2");
}
#[test]
fn a_commit_made_with_the_whole_monorepo_shown_is_checked_out_with_other_worktrees() {
    let t = Test::two_workspaces();

    t.add_worktree("other", "topic");
    t.git("ws stop");
    t.write("projects/a/new.txt", "a2\n");
    t.commit("change");
    t.git("checkout -q -b more");

    assert_eq!(t.git("rev-parse --abbrev-ref HEAD"), "more");
}
