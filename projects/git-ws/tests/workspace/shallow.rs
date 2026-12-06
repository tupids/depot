use crate::common::Test;

/// A monorepo with four more commits, a year apart from 2000 on, and a workspace of projects/b
/// with the newest two of its five commits.
fn shallow() -> Test {
    let t = Test::new();

    for year in 0..4 {
        let date = format!("200{year}-01-01T00:00:00");
        let b = format!("b{year}\n");
        let c = format!("c{year}\n");

        t.upstream_at(
            &date,
            &[("projects/b/main.txt", &b), ("projects/c/secret.txt", &c)],
        );
    }

    t.clone("projects/b --fetch-depth=2");

    t
}

fn commits(t: &Test) -> String {
    t.git("rev-list --count HEAD")
}

#[test]
fn since_fetches_only_newer_commits() {
    let t = Test::new();

    t.upstream_at("2090-01-01T00:00:00", &[("projects/b/main.txt", "late\n")]);
    t.clone("projects/b --since=2080-01-01");

    assert_eq!(commits(&t), "1");
    assert_eq!(t.read("main.txt"), "late\n");
    t.assert_settled();
}

#[test]
fn fetch_depth_fetches_that_many_commits() {
    let t = shallow();

    assert_eq!(commits(&t), "2");
    assert_eq!(t.read("main.txt"), "b3\n");
    t.assert_settled();
}

#[test]
fn fetch_depth_counts_commits_and_not_steps_back() {
    let t = Test::new();
    let commit = |year: u32, name: &str| {
        t.src_write(&format!("projects/b/{name}.txt"), &year.to_string());
        t.src("add -A");
        t.src_at(
            &format!("{year}-01-01T00:00:00"),
            &["commit", "-q", "-m", &year.to_string()],
        );
    };

    // A side branch of three commits, merged. `git fetch --depth=3` counts steps back and
    // would bring five commits: the merge, two on main and two on the side branch.
    commit(2027, "main");
    t.src("checkout -q -b side");
    (2028..2031).for_each(|year| commit(year, "side"));
    t.src("checkout -q main");
    commit(2031, "main");
    t.src_at(
        "2032-01-01T00:00:00",
        &["merge", "-q", "--no-ff", "-m", "merge", "side"],
    );

    t.src("push -q origin main");
    t.clone("projects/b --depth=3");

    assert_eq!(
        t.lines("log --format=%s --date-order"),
        ["merge", "2031", "2030"]
    );

    t.assert_settled();
}

#[test]
fn shallow_workspace_pulls_and_pushes() {
    let t = shallow();

    t.write("main.txt", "mine\n");
    t.commit("mine");
    t.upstream("docs/README.md", "docs2\n");
    t.git("pull -q --rebase");
    t.git("push -q");

    assert_eq!(t.pushed("projects/b/main.txt"), "mine");
    assert_eq!(t.pushed("projects/c/secret.txt"), "c3");
    assert_eq!(t.mono("rev-list --count main"), "7");
    assert_eq!(commits(&t), "4");
    t.assert_settled();
}

#[test]
fn fetch_with_a_larger_depth_brings_older_commits() {
    let t = shallow();

    t.git("ws fetch --fetch-depth=50");

    assert_eq!(commits(&t), "5");
    assert_eq!(t.git("show --name-only --format= HEAD~3"), "main.txt");
    t.assert_settled();
}

#[test]
fn fetch_without_options_does_what_git_fetch_does() {
    let t = shallow();

    t.upstream("projects/b/main.txt", "new\n");
    t.git("ws fetch");

    assert_eq!(t.status(), ["## main...origin/main [behind 1]"]);
}

#[test]
fn unshallow_fetches_the_whole_history() {
    let t = shallow();

    t.git("ws fetch --unshallow");

    assert_eq!(commits(&t), "5");
    assert_eq!(t.git("show --name-only --format= HEAD~3"), "main.txt");
    assert!(!t.exists(".git/shallow"));
    t.assert_settled();
}

#[test]
fn unshallow_gives_a_commit_without_a_stand_in_its_parents_back() {
    let t = Test::new();
    let root = "sparse-exclude = [\"later/*\"]\n";

    // The root leaves out a folder that no commit has, so every commit looks the same in the
    // workspace as in the monorepo. Only the commit at the cut gets a stand-in.
    t.upstream_at("2000-01-01T00:00:00", &[(".workspace.toml", root)]);
    t.upstream_at("2001-01-01T00:00:00", &[("README.md", "two\n")]);
    t.upstream_at("2002-01-01T00:00:00", &[("README.md", "three\n")]);
    t.clone("/ --fetch-depth=2");
    assert_eq!(commits(&t), "2");
    assert_eq!(t.lines("for-each-ref refs/replace").len(), 1);

    t.git("ws fetch --unshallow");
    assert_eq!(commits(&t), "4");
    assert!(t.lines("for-each-ref refs/replace").is_empty());
}

#[test]
fn workspace_is_a_full_one_after_unshallow() {
    let t = shallow();

    t.git("ws fetch --unshallow");
    t.write("main.txt", "mine\n");
    t.commit("mine");
    t.upstream("docs/README.md", "docs2\n");
    t.git("pull -q --rebase");
    t.git("push -q");

    assert_eq!(commits(&t), "7");
    t.assert_settled();
}

#[test]
fn unshallow_is_refused_in_a_full_workspace() {
    let t = Test::workspace("b");

    assert!(t.fails("ws fetch --unshallow").contains("full history"));
}

/// Tags the newest commit of the monorepo. Plain `git fetch` only brings a tag together with
/// new commits.
fn tag_upstream(t: &Test) {
    t.src("tag v1");
    t.src("push -q origin v1");
    t.git("fetch -q");

    assert_eq!(t.git("tag"), "");
}

#[test]
fn fetch_hands_options_to_git_fetch() {
    let t = Test::workspace("b");

    tag_upstream(&t);
    t.git("ws fetch --tags");

    assert_eq!(t.git("tag"), "v1");
    t.assert_settled();
}

#[test]
fn fetch_hands_options_to_git_fetch_in_a_shallow_workspace() {
    let t = shallow();

    tag_upstream(&t);
    t.git("ws fetch --tags");

    assert_eq!(t.git("tag"), "v1");
    assert_eq!(commits(&t), "2");
    t.assert_settled();
}
