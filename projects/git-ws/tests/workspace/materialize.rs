use crate::common::Test;

/// An empty repository outside the monorepo, and its path.
fn mirror(t: &Test) -> String {
    let path = t.tmp().join("mirror.git");
    let path = path.display().to_string();

    t.git(&format!("init -q --bare {path}"));

    path
}

/// Runs git in the repository at `path`.
fn at(t: &Test, path: &str, args: &str) -> String {
    t.git(&format!("--git-dir={path} {args}"))
}

#[test]
fn materialize_prints_a_commit_of_the_view_on_top_of_the_monorepo() {
    let t = Test::workspace("b");
    let mirror = mirror(&t);
    let made = t.git("ws materialize");

    // The commit has the files of the view, on top of the commit of the monorepo.
    assert_eq!(
        t.git(&format!("rev-parse {made}^{{tree}}")),
        t.git("rev-parse HEAD^{tree}")
    );
    assert_eq!(t.git(&format!("rev-parse {made}^")), t.head());
    assert_eq!(t.git("ws materialize"), made);

    // It is the commit of the monorepo as the view shows it, with a line that names both.
    let who = "log -1 --format=%an%n%ae%n%at%n%cn%n%ce%n%ct%n%s";
    let trailer = "log -1 --format=%(trailers:key=Git-Workspace,valueonly)";

    assert_eq!(
        t.git(&format!("{who} {made}")),
        t.git(&format!("{who} HEAD"))
    );
    let named = t.git(&format!("{trailer} {made}"));

    // The line is what `--from` takes.
    assert_eq!(named, format!("{}:/projects/b", t.head()));
    assert_eq!(t.git(&format!("ws materialize --from={named}")), made);

    // The other repository gets the files of the view at its tip, and every commit of the
    // monorepo below it with the hash and the files that it has there.
    t.git(&format!("push -q {mirror} {made}:refs/heads/main"));
    assert_eq!(at(&t, &mirror, "show main:main.txt"), "b");
    assert_eq!(at(&t, &mirror, "rev-parse main^"), t.tip("main"));
    assert_eq!(at(&t, &mirror, "show main^:projects/a/lib.txt"), "a");
    assert_eq!(at(&t, &mirror, "rev-list --count main"), "2");

    t.upstream("projects/b/main.txt", "b2\n");
    t.git("pull -q");

    let next = t.git("ws materialize");

    assert_ne!(next, made);
    t.git(&format!("push -q --force {mirror} {next}:refs/heads/main"));
    assert_eq!(at(&t, &mirror, "show main:main.txt"), "b2");
    assert_eq!(at(&t, &mirror, "rev-parse main^"), t.tip("main"));
}

#[test]
fn squash_leaves_the_history_of_the_monorepo_out() {
    let t = Test::workspace("b");
    let mirror = mirror(&t);
    let made = t.git("ws materialize --squash");

    t.git(&format!("push -q {mirror} {made}:refs/heads/main"));

    // One commit, and nothing of the monorepo but the view.
    assert_eq!(at(&t, &mirror, "rev-list --count main"), "1");
    assert_eq!(at(&t, &mirror, "show main:main.txt"), "b");
    assert!(!at(&t, &mirror, "rev-list --objects --all").contains("projects"));

    let message = at(&t, &mirror, "log -1 --format=%B main");

    assert_eq!(
        message,
        format!(
            "init\n\nGit-Workspace: {}:/projects/b\nCo-authored-by: git-ws <git-ws@noreply.invalid>",
            t.tip("main")
        )
    );
}

#[test]
fn materialize_takes_another_view() {
    let t = Test::two_workspaces();
    let made = t.git("ws materialize --from=projects/c");

    assert_eq!(t.git(&format!("show {made}:secret.txt")), "c");

    t.git("ws switch projects/c");
    assert_eq!(t.git("ws materialize"), made);
}

#[test]
fn materialize_leaves_out_the_folders_that_the_view_leaves_out() {
    let t = Test::new();

    t.upstream_files(&[
        (".workspace.toml", "sparse-exclude = [\"projects/*\"]\n"),
        ("projects/.gitkeep", ""),
    ]);
    t.clone("/");

    let made = t.git("ws materialize");
    let files = t.git(&format!("ls-tree -r --name-only {made}"));

    assert!(files.contains("README.md") && files.contains("projects/.gitkeep"));
    assert!(!files.contains("projects/b"), "{files}");

    // The same from a clone that shows another view.
    t.git("ws switch projects/b");
    assert_eq!(t.git("ws materialize --from=/"), made);
}

#[test]
fn a_push_through_origin_sends_a_materialized_commit_as_it_is() {
    let t = Test::workspace("b");
    let made = t.git("ws materialize");
    let squashed = t.git("ws materialize --squash");

    t.git(&format!("push -q origin {made}:refs/heads/release"));
    t.git(&format!("push -q origin {squashed}:refs/heads/squashed"));

    // The monorepo gets the commits with their hashes and the files of the view at the top.
    assert_eq!(t.tip("release"), made);
    assert_eq!(t.tip("squashed"), squashed);
    assert_eq!(t.mono("show release:main.txt"), "b");
}

#[test]
fn materialize_refuses_changed_files_without_allow_dirty() {
    let t = Test::workspace("b");

    t.write("main.txt", "changed\n");

    let (_, errors) = t.run(t.command(&t.workspace, &["ws", "materialize"]), false);

    assert!(errors.contains("--allow-dirty"), "{errors}");

    // The commit has the committed file.
    let made = t.git("ws materialize --allow-dirty");

    assert_eq!(t.git(&format!("show {made}:main.txt")), "b");
}

#[test]
fn materialize_leaves_the_local_mappings_out_without_allow_local() {
    let t = Test::two_workspaces();

    t.write(".git/info/exclude", ".workspace.local.toml\n");
    t.write(
        ".workspace.local.toml",
        "[mappings]\n\".modules/c\" = \"/projects/c\"\n",
    );
    t.git("ws switch .");

    let made = t.git("ws materialize");
    let local = t.git("ws materialize --allow-local");

    assert!(
        !t.git(&format!("ls-tree -r --name-only {made}"))
            .contains(".modules/c")
    );
    assert_eq!(t.git(&format!("show {local}:.modules/c/secret.txt")), "c");
}

#[test]
fn materialize_flushes_the_commits_that_are_not_pushed() {
    let t = Test::workspace("b");

    t.write("main.txt", "b2\n");
    t.commit_in_view("change b");

    let made_in_view = t.head();
    let made = t.git("ws materialize");

    // The branch sits on the monorepo commit that the push sends, and the materialized commit is
    // built on it.
    assert_ne!(t.head(), made_in_view);
    assert_eq!(t.git(&format!("rev-parse {made}^")), t.head());
    assert_eq!(t.git(&format!("show {made}:main.txt")), "b2");
    assert_eq!(t.git("status --porcelain"), "");

    t.git("push -q");
    assert_eq!(t.tip("main"), t.head());
}

#[test]
fn a_push_through_origin_rewrites_a_commit_that_only_copies_the_trailer() {
    let t = Test::workspace("b");
    let made = t.git("ws materialize");

    let message = t.git(&format!("log -1 --format=%B {made}"));
    let tree = format!("{made}^{{tree}}");
    let parent = format!("{made}^");
    let changed = format!("copy\n\n{message}");
    let command = t.command(
        &t.workspace,
        &["commit-tree", &tree, "-p", &parent, "-m", &changed],
    );
    let copy = t.run(command, true).0;

    t.git(&format!("push -q origin {copy}:refs/heads/copy"));
    assert_ne!(t.tip("copy"), copy);
}
