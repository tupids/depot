use crate::common::Test;

#[test]
fn clone_refuses_a_mapping_to_nothing() {
    let t = Test::new();

    assert!(t.clone_fails("--view=projects/d").contains("nope"));
    assert!(!t.view.exists());
}

#[test]
fn hooks_start_the_program_by_its_link_on_the_path() {
    let mut t = Test::new();
    let links = t.tmp().join("links");
    let link = links.join("git-view");
    let old = std::env::var("PATH").unwrap();

    std::fs::create_dir(&links).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_git-view"), &link).unwrap();
    t.env.push(("PATH", format!("{}:{old}", links.display())));
    t.clone("--view=projects/b");

    let hook = t.read(".git/hooks/post-checkout");

    assert!(hook.contains(link.to_str().unwrap()), "{hook}");
    t.upstream("projects/b/main.txt", "upstream\n");
    t.git("pull -q");
    assert_eq!(t.read("main.txt"), "upstream\n");
}

#[test]
fn head_is_the_commit_of_the_monorepo() {
    let t = Test::view("b");

    assert_eq!(t.head(), t.tip("main"));
    assert_eq!(t.status(), ["## main...origin/main"]);
}

#[test]
fn mapped_folders_are_shown_at_their_keys() {
    let t = Test::view("b");

    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.read(".modules/a/lib.txt"), "a\n");
    assert_eq!(t.read(".workspace/README.md"), "ws\n");
    assert_eq!(t.read(".workspace/docs/README.md"), "docs\n");
    assert!(!t.exists("projects"));
}

#[test]
fn log_follows_a_mapped_file() {
    let t = Test::view("b");

    assert_eq!(
        t.git("log --format=%H -- .modules/a/lib.txt"),
        t.tip("main")
    );
}

#[test]
fn old_commit_is_checked_out_in_the_layout_of_the_view() {
    let t = Test::view("b");
    let first = t.head();

    t.upstream("projects/b/main.txt", "b2\n");
    t.git("pull -q");
    t.git(&format!("checkout -q --detach {first}"));

    assert_eq!(t.read("main.txt"), "b\n");
    assert!(!t.exists("projects"));
}

#[test]
fn clone_hands_options_to_git_clone() {
    let t = Test::new();

    t.clone("--view=projects/b -c view.test=yes --no-tags");

    assert_eq!(t.git("config view.test"), "yes");
    assert_eq!(t.git("config remote.remote-origin.tagOpt"), "--no-tags");
}

#[test]
fn install_writes_the_hooks_and_settings_again() {
    let t = Test::view("b");
    let hook = t.view.join(".git/hooks/reference-transaction");

    std::fs::remove_file(&hook).unwrap();
    t.git("config --unset remote.origin.receivepack");
    t.git("view install");

    assert!(hook.exists());
    t.write("main.txt", "b2\n");
    t.commit("after install");
    t.git("push -q");
    t.assert_settled();
}

#[test]
fn commands_say_when_they_are_not_in_a_view() {
    let mut t = Test::new();

    t.view = t.src.clone();

    assert!(t.fails("view install").contains("not a view"));
    assert!(
        t.fails("view switch projects/b")
            .contains("git view enable")
    );
}
