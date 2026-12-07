//! A workspace keeps working when git runs without its hooks, and when a hook fails.

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;

use crate::common::{REV, Test};

const CLIENT_HOOKS: [&str; 4] = [
    "reference-transaction",
    "post-checkout",
    "pre-rebase",
    "post-rewrite",
];

/// Points the hooks of the workspace at `program` in place of git ws.
fn point_hooks_at(t: &Test, program: &str) {
    for name in CLIENT_HOOKS {
        let file = t.workspace.join(".git/hooks").join(name);
        let script = std::fs::read_to_string(&file).unwrap();
        let pointed = script.replace(env!("CARGO_BIN_EXE_git-ws"), program);

        assert_ne!(pointed, script);
        std::fs::write(&file, pointed).unwrap();
    }
}

#[test]
fn a_commit_goes_on_when_git_ws_is_missing() {
    let t = Test::workspace("b");

    point_hooks_at(&t, "/nowhere/git-ws");
    t.write("main.txt", "b2\n");
    t.git("add -A");

    let said = t.says("commit -q -m change");

    assert!(said.contains("/nowhere/git-ws"), "{said}");

    // The next command of git ws writes the hooks again, and turns the commit into a commit of
    // the monorepo.
    t.git("ws status");

    let hook = std::fs::read_to_string(t.workspace.join(".git/hooks/reference-transaction"));

    assert!(hook.unwrap().contains(env!("CARGO_BIN_EXE_git-ws")));
    assert_eq!(t.oplog(REV)[0], t.head());
}

#[test]
fn a_commit_goes_on_when_git_ws_crashes() {
    let t = Test::workspace("b");
    let crash = t.tmp().join("crash");

    std::fs::write(&crash, "#!/bin/sh\nexit 101\n").unwrap();
    std::fs::set_permissions(&crash, Permissions::from_mode(0o755)).unwrap();
    point_hooks_at(&t, crash.to_str().unwrap());
    t.write("main.txt", "b2\n");
    t.git("add -A");

    let said = t.says("commit -q -m change");

    assert!(said.contains("git goes on"), "{said}");
    assert_eq!(t.subjects(1), ["change"]);
}

#[test]
fn commits_made_without_the_hooks_are_caught_up() {
    let t = Test::workspace("b");

    t.git("checkout -q -b topic");
    t.write("one.txt", "1\n");
    t.commit_in_view("one");
    t.git("-c core.hooksPath=/dev/null checkout -q main");
    t.write("two.txt", "2\n");
    t.commit_in_view("two");

    let said = t.says("ws status");

    assert!(said.contains("topic"), "{said}");
    assert_eq!(t.oplog(REV)[0], t.head());

    let topic = t.git("rev-parse topic");

    t.git("push -q origin topic");
    assert_eq!(t.tip("topic"), topic);
}

#[test]
fn a_stash_made_in_a_view_comes_back_in_another() {
    let t = Test::workspace("b");

    t.write("main.txt", "b2\n");
    t.git("stash -q");
    t.git("ws stop");
    t.git("stash pop -q");

    assert_eq!(t.read("projects/b/main.txt"), "b2\n");
    assert_eq!(t.lines("status --porcelain"), [" M projects/b/main.txt"]);
}

#[test]
fn a_commit_without_a_branch_comes_along_to_another_view() {
    let t = Test::two_workspaces();

    t.git("checkout -q --detach");
    t.write("local.txt", "local\n");
    t.commit_in_view("local");
    t.git("ws switch projects/c");

    assert_eq!(t.read("secret.txt"), "c\n");

    t.git("ws stop");

    assert_eq!(t.read("projects/b/local.txt"), "local\n");
    assert_eq!(t.lines("status --porcelain"), Vec::<String>::new());
}

#[test]
fn a_commit_goes_on_when_git_ws_fails() {
    let t = Test::workspace("b");

    std::fs::write(t.workspace.join(".git/ws-map"), "damaged\n").unwrap();
    t.write("main.txt", "b2\n");
    t.git("add -A");

    let said = t.says("commit -q -m change");

    assert!(said.contains("ws-map"), "{said}");
    assert!(said.contains("git goes on"), "{said}");
    assert_eq!(t.subjects(1), ["change"]);
}
