use crate::common::{REV, Test, WORKSPACE_B};

/// WORKSPACE_B with projects/c shown as .modules/c.
fn with_c() -> String {
    format!("{WORKSPACE_B}\".modules/c\" = \"projects/c\"\n")
}

#[test]
fn pull_brings_changes_of_mapped_folders() {
    let t = Test::workspace("b");

    t.upstream("docs/README.md", "docs2\n");
    t.git("pull -q");

    assert_eq!(t.read(".workspace/docs/README.md"), "docs2\n");
    t.assert_settled();
}

#[test]
fn pull_shows_only_the_files_of_the_workspace() {
    let t = Test::workspace("b");
    let both = [
        ("projects/c/secret.txt", "c2\n"),
        ("projects/b/main.txt", "b2\n"),
    ];

    t.upstream_files(&both);
    t.git("pull -q");

    assert_eq!(t.git("show --name-only --format= HEAD"), "main.txt");
}

#[test]
fn pull_lays_out_a_changed_workspace_toml() {
    let t = Test::workspace("b");

    t.upstream("projects/b/.workspace.toml", &with_c());
    t.git("pull -q");

    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    t.assert_settled();
}

/// A workspace of projects/b, and a commit in the monorepo that removes a folder the workspace
/// maps.
fn docs_removed() -> Test {
    let t = Test::workspace("b");

    t.src("rm -q -r docs");
    t.src("commit -q -m drop");
    t.src("push -q origin main");

    t
}

#[test]
fn pull_stops_before_a_commit_that_the_workspace_cannot_show() {
    let t = docs_removed();
    let head = t.head();

    assert!(t.says("pull -q").contains("main stays at"));
    assert_eq!(t.head(), head);
    assert_eq!(t.read(".workspace/docs/README.md"), "docs\n");
    assert_eq!(t.status(), ["## main...origin/main"]);
}

#[test]
fn pull_goes_on_once_workspace_toml_is_right_again() {
    let t = docs_removed();

    t.git("pull -q");
    t.upstream(
        "projects/b/.workspace.toml",
        &WORKSPACE_B.replace("\".workspace/docs\" = \"docs\"\n", ""),
    );

    assert!(!t.says("pull -q").contains("stays at"));
    assert!(!t.exists(".workspace/docs"));
    t.assert_settled();
}

#[test]
fn pull_with_rebase_lays_out_a_changed_workspace_toml_under_local_work() {
    let t = Test::workspace("b");

    t.write("main.txt", "mine\n");
    t.commit("mine");
    t.write("main.txt", "work\n");
    t.upstream("projects/b/.workspace.toml", &with_c());
    t.git("pull -q --rebase --autostash");

    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    assert_eq!(t.subjects(2), ["mine", "upstream"]);
    assert_eq!(
        t.status(),
        ["## main...origin/main [ahead 1]", " M main.txt"]
    );
}

#[test]
fn pull_keeps_set_aside_changes_that_conflict_in_the_stash_list() {
    let t = Test::workspace("b");

    t.write("mine.txt", "mine\n");
    t.commit("mine");
    t.write("main.txt", "work\n");
    t.upstream_files(&[
        ("projects/b/.workspace.toml", &with_c()),
        ("projects/b/main.txt", "theirs\n"),
    ]);

    let said = t.says("pull -q --rebase --autostash");

    assert!(said.contains("git stash list"), "{said}");
    assert_eq!(t.git("stash list").lines().count(), 1);
    assert!(t.read("main.txt").contains("<<<<<<<"));

    // Once the conflict is resolved, the workspace is laid out by the new mappings.
    t.write("main.txt", "work\n");
    t.git("reset -q");
    t.git("ws switch");
    assert_eq!(t.read("main.txt"), "work\n");
    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
}

#[test]
fn pull_with_a_merge_lays_out_a_changed_workspace_toml_under_local_work() {
    let t = Test::workspace("b");

    t.write("mine.txt", "mine\n");
    t.commit("mine");
    t.write("main.txt", "work\n");
    t.upstream("projects/b/.workspace.toml", &with_c());
    t.git("pull -q --no-rebase --no-edit --autostash");

    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    assert_eq!(t.read("main.txt"), "work\n");
    assert_eq!(t.git("stash list"), "");

    // The merge is a commit of the monorepo already, so the push keeps its hash.
    let merged = t.head();

    assert_eq!(t.oplog(REV)[0], t.head());
    t.git("push -q");
    assert_eq!(t.tip("main"), merged);
}
