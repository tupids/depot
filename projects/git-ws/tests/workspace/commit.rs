use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;

use crate::common::{REV, Test, WORKSPACE_B};

#[test]
fn a_commit_in_a_view_becomes_the_commit_that_the_push_sends() {
    let t = Test::workspace("b");

    t.write("main.txt", "b2\n");
    t.commit("change b");

    let made = t.head();

    // The commit already has the hash that the monorepo gets, and the files stay as they are.
    assert_eq!(t.oplog(REV)[0], t.head());
    assert_eq!(t.git("status --porcelain"), "");

    t.git("push -q");
    assert_eq!(t.tip("main"), made);
    assert_eq!(t.head(), made);
}

#[test]
fn a_commit_without_a_branch_is_flushed_too() {
    let t = Test::workspace("b");

    t.git("checkout -q --detach");
    t.write("main.txt", "b2\n");
    t.commit("change b");

    let made = t.head();

    t.git(&format!("push -q origin {made}:refs/heads/main"));
    assert_eq!(t.tip("main"), made);
}

#[test]
fn a_rebase_flushes_every_commit_it_picks() {
    let t = Test::workspace("b");

    t.write("one.txt", "1\n");
    t.commit("one");
    t.write("two.txt", "2\n");
    t.commit("two");
    t.upstream("README.md", "root2\n");
    t.git("pull -q --rebase");

    let made = t.head();

    assert_eq!(t.oplog(REV)[0], t.head());
    t.git("push -q");
    assert_eq!(t.tip("main"), made);
    assert_eq!(t.tip("main~2"), t.src("rev-parse HEAD"));
}

#[test]
fn a_commit_that_cannot_become_a_monorepo_commit_is_refused() {
    let t = Test::workspace("b");

    t.write(
        ".workspace.toml",
        &format!("{WORKSPACE_B}\"x\" = \"nope\"\n"),
    );
    t.git("add -A");

    let before = t.head();

    assert!(t.fails("commit -q -m broken").contains("nope"));
    assert_eq!(t.head(), before);
}

#[test]
fn op_restore_takes_back_a_commit_that_is_not_pushed() {
    let t = Test::workspace("b");

    t.write("main.txt", "b2\n");
    t.commit("one");
    t.write("main.txt", "b3\n");
    t.commit("two");

    // The first commit is a commit of the monorepo, which the view can show without a branch.
    t.git("ws op restore @{1}");
    assert_eq!(t.read("main.txt"), "b2\n");
    assert_eq!(t.status(), ["## HEAD (no branch)"]);
}

#[test]
fn a_patch_that_cannot_become_a_monorepo_commit_is_refused() {
    let t = Test::workspace("b");
    let patches = t.tmp().join("patches");

    t.write(
        ".workspace.toml",
        &format!("{WORKSPACE_B}\"x\" = \"nope\"\n"),
    );
    t.commit_in_view("broken");
    t.git(&format!("format-patch -q -1 -o {}", patches.display()));
    t.git("reset -q --hard HEAD~");

    let before = t.head();
    let patch = patches.join("0001-broken.patch");

    // `git am` runs no commit hook, so the move of the branch is refused.
    assert!(
        t.fails(&format!("am -q {}", patch.display()))
            .contains("nope")
    );
    assert_eq!(t.head(), before);
}

#[test]
fn a_hook_of_an_earlier_version_writes_the_hooks_again() {
    let t = Test::workspace("b");
    let hook = t.workspace.join(".git/hooks/post-commit");
    let dir = t.workspace.join(".git");

    t.write(
        ".git/hooks/post-commit",
        &format!(
            "#!/bin/sh\nexec git-ws git-hook committed {}\n",
            dir.display()
        ),
    );
    std::fs::set_permissions(&hook, Permissions::from_mode(0o755)).unwrap();
    t.write("main.txt", "b2\n");
    t.git("add -A");

    assert!(t.says("commit -q -m change").contains("written again"));
    assert!(!hook.exists());
}

#[test]
fn a_rebase_without_a_branch_is_flushed_at_its_end() {
    let t = Test::workspace("b");

    t.git("checkout -q --detach");
    t.write("one.txt", "1\n");
    t.commit("one");
    t.upstream("README.md", "root2\n");
    t.git("fetch -q");
    t.git("rebase -q origin/main");
    assert_eq!(t.oplog(REV)[0], t.head());

    let made = t.head();

    t.git(&format!("push -q origin {made}:refs/heads/main"));
    assert_eq!(t.tip("main"), made);
}
