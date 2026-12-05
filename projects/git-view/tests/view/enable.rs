use crate::common::Test;

/// A plain `git clone` of the monorepo with a commit that is not pushed, a changed file and
/// an untracked file.
fn plain() -> Test {
    let t = Test::new();

    t.src("push -q origin main:other");
    t.src(&format!("clone -q {} {}", t.url, t.view.display()));
    t.write("projects/b/main.txt", "b-local\n");
    t.commit("local");
    t.write("projects/a/lib.txt", "a-work\n");
    t.write("projects/b/.env", "env\n");

    t
}

/// A plain clone that was made a view and shows projects/b.
fn enabled() -> Test {
    let t = plain();

    t.git("view enable --yes");
    t.git("view switch projects/b");

    t
}

/// Everything that tells a view from a plain clone, apart from the checked out files.
fn state(t: &Test) -> Vec<String> {
    let names = |folder: &str| {
        let entries = std::fs::read_dir(t.view.join(".git").join(folder)).unwrap();

        entries.map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
    };

    let mut state = t.lines("config --local -l");

    state.extend(names("hooks"));
    state.extend(names("").filter(|name| name.starts_with("view")));
    state.sort();
    state.extend(t.lines("for-each-ref"));
    state.extend(t.status());

    state
}

#[test]
fn enable_asks_before_it_changes_the_clone() {
    let t = plain();
    let before = state(&t);

    assert!(t.fails("view enable").contains("--yes"));
    assert_eq!(state(&t), before);
}

#[test]
fn enable_makes_origin_the_view_itself() {
    let t = plain();

    t.git("view enable --yes");

    assert_eq!(t.lines("remote"), ["origin", "remote-origin"]);
    assert_eq!(t.lines("branch -r"), ["  origin/main", "  origin/other"]);
}

#[test]
fn enable_leaves_commits_and_files_alone() {
    let t = plain();
    let before = t.status();

    t.git("view enable -y");

    assert_eq!(t.status(), before);
    assert_eq!(t.read("projects/b/main.txt"), "b-local\n");
}

#[test]
fn enable_is_refused_in_a_view() {
    let t = Test::view("b");

    assert!(t.fails("view enable --yes").contains("already a view"));
}

#[test]
fn enable_refuses_a_clone_with_a_hook_that_the_view_needs() {
    let t = plain();

    t.write(".git/hooks/post-checkout", "#!/bin/sh\n");

    assert!(t.fails("view enable --yes").contains("post-checkout hook"));
}

#[test]
fn enabled_clone_shows_a_project_with_the_work_of_the_clone() {
    let t = enabled();

    assert_eq!(t.read("main.txt"), "b-local\n");
    assert_eq!(t.read(".modules/a/lib.txt"), "a-work\n");
    assert_eq!(t.read(".env"), "env\n");
    assert_eq!(t.subjects(1), ["local"]);
}

#[test]
fn branch_from_before_the_project_does_not_stop_a_switch() {
    let t = Test::new();

    t.src(&format!("clone -q {} {}", t.url, t.view.display()));
    t.git("checkout -q -b old");
    t.git("rm -q -r projects/b");
    t.commit("without b");
    t.git("checkout -q main");
    t.git("view enable --yes");
    t.git("view switch projects/b");

    let old = t.git("rev-parse old");

    t.git("view stop");

    assert_eq!(t.git("rev-parse old"), old);
    assert_eq!(t.read("projects/b/main.txt"), "b\n");
}

#[test]
fn enabled_clone_pushes_through_the_view() {
    let t = enabled();

    t.git("push -q");

    assert_eq!(t.changed(), ["projects/b/main.txt"]);
}

#[test]
fn disable_leaves_no_trace_of_the_view() {
    let t = plain();
    let before = state(&t);

    t.git("view enable --yes");
    t.git("view disable --yes");

    assert_eq!(state(&t), before);
}

#[test]
fn disable_asks_before_it_changes_the_view() {
    let t = Test::view("b");

    assert!(t.fails("view disable").contains("--yes"));
    t.assert_settled();
}

#[test]
fn disable_shows_the_whole_monorepo_first() {
    let t = enabled();
    let work = [" M projects/a/lib.txt", "?? projects/b/.env"];

    t.git("view disable --yes");

    assert_eq!(t.status()[1..], work);
    assert_eq!(t.read("projects/b/main.txt"), "b-local\n");
    assert_eq!(t.git("remote get-url origin"), t.url);
    assert_eq!(
        t.git("for-each-ref refs/replace refs/view refs/namespaces refs/notes"),
        ""
    );
}

#[test]
fn disable_leaves_no_file_of_the_view_after_a_push() {
    let t = enabled();

    t.git("push -q");
    t.git("view disable --yes");

    assert_eq!(
        state(&t)
            .iter()
            .filter(|line| line.starts_with("view"))
            .count(),
        0
    );
}

#[test]
fn plain_git_works_after_disable() {
    let t = enabled();

    t.git("push -q");
    t.git("view disable --yes");
    t.upstream("docs/README.md", "docs2\n");
    t.git("pull -q");

    assert_eq!(t.read("docs/README.md"), "docs2\n");
    assert_eq!(t.head(), t.tip("main"));
}
