use crate::common::Test;

/// A workspace of projects/b with one commit that changes `name`, not pushed yet.
fn edited(name: &str) -> Test {
    let t = Test::workspace("b");

    t.write(name, "edit\n");
    t.commit("edit");

    t
}

#[test]
fn push_puts_files_at_their_place_in_the_monorepo() {
    let t = Test::workspace("b");

    t.write(".modules/a/lib.txt", "a2\n");
    t.write("new.txt", "new\n");
    t.commit("edit");
    t.git("push -q");

    assert_eq!(t.changed(), ["projects/a/lib.txt", "projects/b/new.txt"]);
}

#[test]
fn push_moves_the_branch_onto_the_monorepo_commit() {
    let t = Test::workspace("b");

    t.write("main.txt", "edit\n");
    t.commit_in_view("edit");

    let local = t.head();

    t.git("push -q");

    assert_ne!(t.head(), local);
    assert_eq!(t.subjects(2), ["edit", "init"]);
    assert_eq!(t.git("show --name-only --format= HEAD"), "main.txt");
    t.assert_settled();
}

#[test]
fn push_is_refused_when_the_monorepo_has_moved() {
    let t = edited("main.txt");

    t.upstream("docs/README.md", "docs2\n");

    assert!(t.fails("push").contains("git pull --rebase"));
}

#[test]
fn push_after_a_rebase_onto_the_monorepo() {
    let t = edited("main.txt");

    t.upstream("docs/README.md", "docs2\n");
    t.git("pull -q --rebase");
    t.git("push -q");

    assert_eq!(t.subjects(3), ["edit", "upstream", "init"]);
    assert_eq!(t.read(".workspace/docs/README.md"), "docs2\n");
    assert_eq!(t.changed(), ["projects/b/main.txt"]);
    t.assert_settled();
}

#[test]
fn push_after_a_merge_keeps_the_changes_outside_the_workspace() {
    let t = edited("main.txt");

    t.upstream("projects/c/secret.txt", "c2\n");
    t.git("pull -q --no-rebase --no-edit");
    t.git("push -q");

    assert_eq!(t.mono("rev-list --parents -1 main").split(' ').count(), 3);
    assert_eq!(t.pushed("projects/c/secret.txt"), "c2");
    assert_eq!(t.pushed("projects/b/main.txt"), "edit");
    t.assert_settled();
}

#[test]
fn amended_commit_needs_a_forced_push() {
    let t = edited("main.txt");

    t.git("push -q");
    t.write("main.txt", "amended\n");
    t.git("commit -q -a --amend --no-edit");

    assert!(t.fails("push").contains("rejected"));
}

#[test]
fn forced_push_replaces_the_amended_commit() {
    let t = edited("main.txt");

    t.git("push -q");

    let below = t.tip("main~1");

    t.write("main.txt", "amended\n");
    t.git("commit -q -a --amend --no-edit");
    t.git("push -q --force-with-lease");

    assert_eq!(t.pushed("projects/b/main.txt"), "amended");
    assert_eq!(t.tip("main~1"), below);
    assert_eq!(t.pushed_subjects(2), ["edit", "init"]);
    t.assert_settled();
}

#[test]
fn forced_push_removes_a_commit_that_a_rebase_dropped() {
    let t = Test::workspace("b");

    for text in ["one", "two", "three"] {
        t.write("main.txt", text);
        t.commit(text);
        t.git("push -q");
    }

    let drop_first = ["rebase", "-q", "-i", "-X", "theirs", "HEAD~2"];
    let mut rebase = t.command(&t.workspace, &drop_first);

    rebase.env("GIT_SEQUENCE_EDITOR", "sed -i 1s/^pick/drop/");
    t.run(rebase, true);
    t.git("push -q --force-with-lease");

    assert_eq!(t.pushed_subjects(3), ["three", "one", "init"]);
    t.assert_settled();
}

#[test]
fn forced_push_after_a_reset() {
    let t = edited("main.txt");

    t.git("push -q");
    t.git("reset -q --hard HEAD~1");
    t.git("push -q --force-with-lease");

    assert_eq!(t.pushed_subjects(1), ["init"]);
    assert_eq!(t.read("main.txt"), "b\n");
    t.assert_settled();
}

#[test]
fn forced_push_cannot_remove_a_commit_that_changes_another_project() {
    let t = Test::workspace("b");
    let both = [
        ("projects/c/secret.txt", "c2\n"),
        ("projects/b/main.txt", "b2\n"),
    ];

    t.upstream_files(&both);
    t.git("pull -q");

    // The workspace refuses the reset itself, so it is done on the whole monorepo.
    assert!(
        t.fails("reset --hard HEAD~1")
            .contains("changes files outside of the workspace `/projects/b`")
    );
    t.git("ws switch *");
    t.git("reset -q --hard HEAD~1");
    t.git("ws switch projects/b");

    assert!(
        t.fails("push --force-with-lease")
            .contains("outside this workspace")
    );
}

#[test]
fn new_branch_is_pushed_to_the_monorepo() {
    let t = edited("main.txt");

    t.git("switch -q -c feature");
    t.git("push -q -u origin feature");

    assert_eq!(t.mono("show feature:projects/b/main.txt"), "edit");
    assert_eq!(t.status(), ["## feature...origin/feature"]);
}

#[test]
fn merged_branch_keeps_its_commits_in_the_monorepo() {
    let t = Test::workspace("b");

    t.git("switch -q -c feature");
    t.write("feature.txt", "f\n");
    t.commit("feature");
    t.git("push -q -u origin feature");
    t.git("switch -q main");
    t.write("main.txt", "b2\n");
    t.commit("main");
    t.git("merge -q --no-edit origin/feature");
    t.git("push -q");

    assert_eq!(t.tip("main^2"), t.tip("feature"));
    assert_eq!(t.pushed("projects/b/feature.txt"), "f");
    t.assert_settled();
}

#[test]
fn only_branches_can_be_pushed() {
    let t = Test::workspace("b");

    t.git("tag v1");

    assert!(t.fails("push origin v1").contains("only branch updates"));
}

#[test]
fn push_works_without_the_hook_that_moves_the_branch() {
    let t = Test::workspace("b");

    std::fs::remove_file(t.workspace.join(".git/hooks/reference-transaction")).unwrap();

    for text in ["one", "two"] {
        t.write("main.txt", text);
        t.commit(text);
        t.git("push -q");
    }

    assert_eq!(t.pushed_subjects(2), ["two", "one"]);
    t.git("pull -q --rebase");
    t.assert_settled();
}

#[test]
fn signed_commit_is_signed_again_for_the_monorepo() {
    let t = Test::workspace("b");
    let key = t.tmp().join("key");
    let key = key.to_str().unwrap();
    let mut keygen = std::process::Command::new("ssh-keygen");

    keygen.args(["-q", "-t", "ed25519", "-N", "", "-f", key]);
    t.run(keygen, true);

    let signer = format!(
        "t@example.com {}",
        std::fs::read_to_string(format!("{key}.pub")).unwrap()
    );

    let signers = t.tmp().join("signers");

    std::fs::write(&signers, signer).unwrap();
    t.git("config gpg.format ssh");
    t.git(&format!("config user.signingkey {key}"));
    t.git("config commit.gpgsign true");
    t.write(".modules/a/lib.txt", "signed\n");
    t.commit("signed");

    let who = "log -1 --format=%an%ae%at%cn%ce%ct%s";
    let mine = t.git(who);

    t.git("push -q");

    let allowed = format!("gpg.ssh.allowedSignersFile={}", signers.display());

    t.mono(&format!(
        "-c gpg.format=ssh -c {allowed} verify-commit main"
    ));

    assert_eq!(t.mono(&format!("{who} main")), mine);
    t.assert_settled();
}

/// A library with its own history, and a workspace of projects/b that has it as a subtree.
fn with_subtree() -> (Test, std::path::PathBuf) {
    let t = Test::workspace("b");
    let lib = t.tmp().join("lib");

    std::fs::create_dir(&lib).unwrap();
    t.run(t.command(&lib, &["init", "-q", "-b", "main"]), true);
    release(&t, &lib, "1");
    t.git(&format!(
        "subtree add -q --prefix=vendor/lib {} main",
        lib.display()
    ));

    (t, lib)
}

/// A new commit in the library. Returns its id.
fn release(t: &Test, lib: &std::path::Path, text: &str) -> String {
    std::fs::write(lib.join("lib.c"), text).unwrap();
    t.run(t.command(lib, &["add", "-A"]), true);
    t.run(t.command(lib, &["commit", "-q", "-m", text]), true);

    t.run(t.command(lib, &["rev-parse", "HEAD"]), true).0
}

fn pull_subtree(t: &Test, lib: &std::path::Path) {
    let pull = [
        "subtree",
        "pull",
        "-q",
        "--prefix=vendor/lib",
        "-m",
        "update lib",
    ];

    let mut command = t.command(&t.workspace, &pull);

    command.arg(lib).arg("main");
    t.run(command, true);
}

#[test]
fn subtree_keeps_the_commits_of_the_library() {
    let (t, lib) = with_subtree();

    t.git("push -q");

    assert_eq!(
        t.tip("main^2"),
        t.run(t.command(&lib, &["rev-parse", "HEAD"]), true).0
    );

    assert_eq!(t.pushed("projects/b/vendor/lib/lib.c"), "1");
    assert_eq!(t.read("vendor/lib/lib.c"), "1");
    t.assert_settled();
}

#[test]
fn subtree_update_is_pushed_on_top() {
    let (t, lib) = with_subtree();

    t.git("push -q");

    let first = t.tip("main^2");
    let second = release(&t, &lib, "2");

    pull_subtree(&t, &lib);
    t.git("push -q");

    assert_eq!(t.tip("main^2"), second);
    assert_eq!(t.tip("main^2^"), first);
    assert_eq!(t.pushed("projects/b/vendor/lib/lib.c"), "2");
    t.assert_settled();
}

#[test]
fn subtree_merge_survives_a_pull_that_merges() {
    let (t, lib) = with_subtree();
    let library = t.run(t.command(&lib, &["rev-parse", "HEAD"]), true).0;

    t.upstream("docs/README.md", "docs2\n");
    t.git("pull -q --no-rebase --no-edit");
    t.git("push -q");

    assert_eq!(t.tip("main^1^2"), library);
    assert_eq!(t.pushed("projects/b/vendor/lib/lib.c"), "1");
    assert_eq!(t.pushed("docs/README.md"), "docs2");
    t.assert_settled();
}
