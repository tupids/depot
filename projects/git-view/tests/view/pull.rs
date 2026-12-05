use crate::common::{Test, VIEW_B};

/// VIEW_B with projects/c shown as .modules/c.
fn with_c() -> String {
    format!("{VIEW_B}\".modules/c\" = \"projects/c\"\n")
}

#[test]
fn pull_brings_changes_of_mapped_folders() {
    let t = Test::view("b");

    t.upstream("docs/README.md", "docs2\n");
    t.git("pull -q");

    assert_eq!(t.read(".workspace/docs/README.md"), "docs2\n");
    t.assert_settled();
}

#[test]
fn pull_shows_only_the_files_of_the_view() {
    let t = Test::view("b");
    let both = [
        ("projects/c/secret.txt", "c2\n"),
        ("projects/b/main.txt", "b2\n"),
    ];

    t.upstream_files(&both);
    t.git("pull -q");

    assert_eq!(t.git("show --name-only --format= HEAD"), "main.txt");
}

#[test]
fn pull_lays_out_a_changed_view_toml() {
    let t = Test::view("b");

    t.upstream("projects/b/view.toml", &with_c());
    t.git("pull -q");

    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    t.assert_settled();
}

/// A view of projects/b, and a commit in the monorepo that removes a folder the view maps.
fn docs_removed() -> Test {
    let t = Test::view("b");

    t.src("rm -q -r docs");
    t.src("commit -q -m drop");
    t.src("push -q origin main");

    t
}

#[test]
fn pull_stops_before_a_commit_that_the_view_cannot_show() {
    let t = docs_removed();
    let head = t.head();

    assert!(t.says("pull -q").contains("main stays at"));
    assert_eq!(t.head(), head);
    assert_eq!(t.read(".workspace/docs/README.md"), "docs\n");
    assert_eq!(t.status(), ["## main...origin/main"]);
}

#[test]
fn pull_goes_on_once_view_toml_is_right_again() {
    let t = docs_removed();

    t.git("pull -q");
    t.upstream(
        "projects/b/view.toml",
        &VIEW_B.replace("\".workspace/docs\" = \"docs\"\n", ""),
    );

    assert!(!t.says("pull -q").contains("stays at"));
    assert!(!t.exists(".workspace/docs"));
    t.assert_settled();
}

#[test]
fn pull_with_rebase_lays_out_a_changed_view_toml_under_local_work() {
    let t = Test::view("b");

    t.write("main.txt", "mine\n");
    t.commit("mine");
    t.write("main.txt", "work\n");
    t.upstream("projects/b/view.toml", &with_c());
    t.git("pull -q --rebase --autostash");

    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    assert_eq!(t.subjects(2), ["mine", "upstream"]);
    assert_eq!(
        t.status(),
        ["## main...origin/main [ahead 1]", " M main.txt"]
    );
}
