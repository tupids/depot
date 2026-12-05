use crate::common::{Test, WORKSPACE_C};

/// A workspace of projects/b, made over a URL with `options`. The monorepo also has the branch
/// `other`, where projects/b differs, and the branch `gone`, where it has no .workspace.toml.
fn with_branches(options: &str) -> Test {
    let mut t = Test::new();

    t.src("checkout -q -b other");
    t.src_write("projects/b/main.txt", "other\n");
    t.src("commit -q -am other");
    t.src("checkout -q -b gone");
    t.src("rm -q projects/b/.workspace.toml");
    t.src("commit -q -m gone");
    t.src("push -q origin other gone");
    t.src("checkout -q main");
    t.upstream("docs/README.md", "docs2\n");
    t.over_transport();
    t.clone(&format!("projects/b {options}"));

    t
}

fn fetched(t: &Test) -> Vec<String> {
    t.lines("for-each-ref --format=%(refname:lstrip=3) refs/ws")
}

#[test]
fn branches_of_the_monorepo_are_listed_once() {
    let t = with_branches("");

    assert_eq!(
        t.lines("branch -r"),
        ["  origin/gone", "  origin/main", "  origin/other"]
    );
}

#[test]
fn checkout_shows_a_branch_in_the_layout_of_the_workspace() {
    let t = with_branches("");

    t.git("checkout -q other");

    assert_eq!(t.read("main.txt"), "other\n");
    assert_eq!(t.head(), t.tip("other"));
    assert_eq!(t.status(), ["## other...origin/other"]);
}

#[test]
fn checkout_keeps_staged_changes() {
    let t = with_branches("");

    t.write("new.txt", "new\n");
    t.git("add new.txt");
    t.git("checkout -q other");

    assert_eq!(t.status(), ["## other...origin/other", "A  new.txt"]);
}

#[test]
fn checkout_of_a_branch_without_the_workspace_is_refused() {
    let t = with_branches("");

    for _ in 0..2 {
        assert!(
            t.fails("checkout gone")
                .contains("does not exist on the branch gone")
        );

        assert_eq!(t.status(), ["## main...origin/main"]);
        assert_eq!(t.read("main.txt"), "b\n");
        assert_eq!(t.lines("branch"), ["* main"]);
    }
}

#[test]
fn detached_checkout_of_a_branch_without_the_workspace_is_refused() {
    let t = with_branches("");

    assert!(
        t.fails("checkout --detach origin/gone")
            .contains("does not exist")
    );

    t.assert_settled();
}

#[test]
fn branch_pushed_from_the_workspace_stays_after_a_fetch() {
    let t = with_branches("");

    t.git("checkout -q -b mine");
    t.write("main.txt", "mine\n");
    t.commit("mine");
    t.git("push -q -u origin mine");
    t.git("fetch -q");

    assert_eq!(t.status(), ["## mine...origin/mine"]);
    assert_eq!(t.git("rev-parse origin/mine"), t.tip("mine"));
}

#[test]
fn branch_made_in_the_monorepo_on_a_fetched_commit_is_listed() {
    let t = with_branches("");

    t.mono("branch twin main");
    t.git("fetch -q");

    assert_eq!(t.git("rev-parse origin/twin"), t.tip("main"));
}

#[test]
fn push_leaves_the_other_branches_alone() {
    let t = with_branches("");
    let branches = t.lines("branch -r -v");

    t.write("main.txt", "b2\n");
    t.commit("edit");
    t.git("push -q");

    assert_eq!(t.lines("branch -r -v")[0], branches[0]);
    assert_eq!(t.lines("branch -r -v")[2], branches[2]);
    t.assert_settled();
}

#[test]
fn single_branch_fetches_only_that_branch() {
    let t = with_branches("-b other --single-branch");

    assert_eq!(fetched(&t), ["other"]);
    assert_eq!(t.read("main.txt"), "other\n");
}

#[test]
fn branch_that_is_not_fetched_is_listed_as_a_placeholder() {
    let t = with_branches("-b other --single-branch");

    assert_eq!(t.lines("branch -r").len(), 3);
    assert!(
        t.git("log --format=%s origin/main")
            .contains("is not in this workspace")
    );
}

#[test]
fn first_checkout_fetches_the_branch() {
    let t = with_branches("-b other --single-branch");

    t.git("checkout -q main");

    assert_eq!(fetched(&t), ["main", "other"]);
    assert_eq!(t.read("main.txt"), "b\n");
    t.assert_settled();
}

/// A workspace of projects/b on main, with a local branch `remove-b` on a commit of the monorepo
/// that has no projects/b. The workspace of projects/c could show that commit.
fn with_a_branch_that_removes_b() -> Test {
    let t = Test::new();

    t.upstream("projects/c/.workspace.toml", WORKSPACE_C);
    t.src("checkout -q -b remove-b");
    t.src("rm -q -r projects/b");
    t.src("commit -q -m remove");
    t.src("push -q origin remove-b");
    t.clone("projects/c");
    t.git("checkout -q remove-b");

    t
}

#[test]
fn switch_refuses_a_project_that_the_branch_does_not_have() {
    let t = with_a_branch_that_removes_b();

    assert!(
        t.fails("ws switch projects/b")
            .contains("no .workspace.toml")
    );
    assert_eq!(t.read("secret.txt"), "c\n");
}

#[test]
fn checkout_of_a_local_branch_that_the_workspace_cannot_show_is_refused() {
    let t = with_a_branch_that_removes_b();

    t.git("checkout -q main");
    t.git("ws switch projects/b");
    t.write(".env", "env\n");

    for _ in 0..2 {
        assert!(
            t.fails("checkout remove-b")
                .contains("does not exist on the branch remove-b")
        );

        assert_eq!(t.status(), ["## main...origin/main", "?? .env"]);
        assert_eq!(t.read("main.txt"), "b\n");
        assert!(!t.exists("projects"));
    }
}

#[test]
fn whole_monorepo_can_check_out_every_branch() {
    let t = with_a_branch_that_removes_b();

    t.git("ws switch *");

    assert!(!t.exists("projects/b"));
    assert_eq!(t.read("projects/c/secret.txt"), "c\n");
}
