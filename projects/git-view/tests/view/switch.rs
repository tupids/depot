use crate::common::Test;

#[test]
fn switch_shows_another_project() {
    let t = Test::two_views();

    t.git("view switch projects/c");

    assert_eq!(t.read("secret.txt"), "c\n");
    assert_eq!(t.read(".modules/a/lib.txt"), "a\n");
    assert!(!t.exists("main.txt"));
    t.assert_settled();
}

#[test]
fn switch_refuses_a_project_with_a_broken_view_toml() {
    let t = Test::two_views();

    assert!(t.fails("view switch projects/d").contains("nope"));
    assert_eq!(t.read("main.txt"), "b\n");
}

#[test]
fn switch_refuses_a_folder_without_view_toml() {
    let t = Test::two_views();

    assert!(t.fails("view switch projects/a").contains("no view.toml"));
}

#[test]
fn stop_shows_the_whole_monorepo() {
    let t = Test::two_views();

    t.git("view stop");

    assert_eq!(t.read("README.md"), "root\n");
    assert_eq!(t.read("projects/b/main.txt"), "b\n");
    assert!(!t.exists(".modules"));
    assert_eq!(t.status(), ["## main...origin/main"]);
}

/// A view of projects/c after a switch from projects/b, where one commit was not pushed.
fn switched_with_a_commit() -> Test {
    let t = Test::two_views();

    t.write("main.txt", "b2\n");
    t.commit("local");
    t.git("view switch projects/c");

    t
}

#[test]
fn commit_that_is_not_pushed_comes_along() {
    let t = switched_with_a_commit();

    assert_eq!(t.subjects(1), ["local"]);
    assert_eq!(t.status(), ["## main...origin/main [ahead 1]"]);
}

#[test]
fn commit_from_another_project_is_pushed_from_this_one() {
    let t = switched_with_a_commit();

    t.git("push -q");

    assert_eq!(t.changed(), ["projects/b/main.txt"]);
    t.assert_settled();
}

#[test]
fn rebase_keeps_what_the_view_does_not_show_of_a_commit() {
    let t = switched_with_a_commit();

    t.upstream("README.md", "root2\n");
    t.git("pull -q --rebase");
    t.git("push -q");

    assert_eq!(t.pushed_subjects(2), ["local", "upstream"]);
    assert_eq!(t.changed(), ["projects/b/main.txt"]);
    assert_eq!(t.pushed("projects/b/main.txt"), "b2");
    t.assert_settled();
}

#[test]
fn commit_made_on_the_whole_monorepo_is_pushed_as_it_is() {
    let t = Test::two_views();

    t.git("view stop");
    t.write("projects/c/secret.txt", "c2\n");
    t.commit("whole");

    let made = t.head();

    t.git("push -q");

    assert_eq!(t.tip("main"), made);
}

#[test]
fn commit_made_on_the_whole_monorepo_comes_along_into_a_view() {
    let t = Test::two_views();

    t.git("view stop");
    t.write("projects/c/secret.txt", "c2\n");
    t.commit("whole");
    t.git("view switch projects/b");

    assert_eq!(t.subjects(1), ["whole"]);
    assert!(!t.exists("projects"));
    t.git("push -q");
    assert_eq!(t.pushed("projects/c/secret.txt"), "c2");
    t.assert_settled();
}

/// A view of projects/b with a changed file, an untracked file, and an untracked file in a
/// folder that projects/c maps too.
fn with_work() -> Test {
    let t = Test::two_views();

    t.write("main.txt", "b-work\n");
    t.write(".env", "b-env\n");
    t.write(".modules/a/.env", "a-env\n");

    t
}

#[test]
fn work_that_is_not_committed_leaves_with_its_project() {
    let t = with_work();

    t.git("view switch projects/c");

    assert!(!t.exists("main.txt"));
    assert!(!t.exists(".env"));
    assert_eq!(t.status(), ["## main...origin/main", "?? .modules/a/.env"]);
}

#[test]
fn work_that_is_not_committed_comes_back_with_its_project() {
    let t = with_work();

    t.git("view switch projects/c");
    t.git("view switch projects/b");

    assert_eq!(t.read("main.txt"), "b-work\n");
    assert_eq!(t.read(".env"), "b-env\n");
    assert_eq!(
        t.status()[1..],
        [" M main.txt", "?? .env", "?? .modules/a/.env"]
    );
}

#[test]
fn stop_puts_work_at_its_place_in_the_monorepo() {
    let t = with_work();

    t.git("view stop");

    let work = [
        " M projects/b/main.txt",
        "?? projects/a/.env",
        "?? projects/b/.env",
    ];

    assert_eq!(t.status()[1..], work);
    assert_eq!(t.read("projects/b/main.txt"), "b-work\n");
}

#[test]
fn work_of_two_projects_meets_in_the_whole_monorepo() {
    let t = with_work();

    t.git("view switch projects/c");
    t.write("secret.txt", "c-work\n");
    t.git("view stop");

    assert_eq!(t.read("projects/b/main.txt"), "b-work\n");
    assert_eq!(t.read("projects/c/secret.txt"), "c-work\n");
}

#[test]
fn file_that_was_only_touched_does_not_stop_a_switch() {
    let t = Test::two_views();

    t.write("main.txt", "b\n");
    t.git("view switch projects/c");

    assert_eq!(t.status(), ["## main...origin/main"]);
}

/// The whole monorepo with staged, changed and untracked files. A switch to projects/c then
/// fails late, after the files were changed, because the staged change removes the project.
fn switch_that_fails() -> (Test, Vec<String>, String) {
    let t = Test::two_views();

    t.git("view stop");
    t.write("projects/b/main.txt", "b-work\n");
    t.write("projects/b/.env", "b-env\n");
    t.git("rm -q -r projects/c");

    let status = t.status();
    let refs = t.git("for-each-ref");

    assert!(t.fails("view switch projects/c").contains("put back"));

    (t, status, refs)
}

#[test]
fn failed_switch_puts_files_and_refs_back() {
    let (t, status, refs) = switch_that_fails();

    assert_eq!(t.status(), status);
    assert_eq!(t.git("for-each-ref"), refs);
    assert_eq!(t.read("projects/b/main.txt"), "b-work\n");
    assert_eq!(t.read("projects/b/.env"), "b-env\n");
    assert!(!t.exists(".git/view-parked"));
}

#[test]
fn view_works_after_a_failed_switch() {
    let (t, _, _) = switch_that_fails();

    t.git("view switch projects/b");

    assert_eq!(t.read("main.txt"), "b-work\n");
    assert_eq!(t.read(".env"), "b-env\n");
}
