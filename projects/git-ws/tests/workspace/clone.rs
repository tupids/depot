use crate::common::Test;

#[test]
fn clone_refuses_a_mapping_to_nothing() {
    let t = Test::new();

    assert!(t.clone_fails("projects/d").contains("nope"));
    assert!(!t.workspace.exists());
}

#[test]
fn hooks_start_the_program_by_its_link_on_the_path() {
    let mut t = Test::new();
    let links = t.tmp().join("links");
    let link = links.join("git-ws");
    let old = std::env::var("PATH").unwrap();

    std::fs::create_dir(&links).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_git-ws"), &link).unwrap();
    t.env.push(("PATH", format!("{}:{old}", links.display())));
    t.clone("projects/b");

    let hook = t.read(".git/hooks/post-checkout");

    assert!(hook.contains(link.to_str().unwrap()), "{hook}");
    t.upstream("projects/b/main.txt", "upstream\n");
    t.git("pull -q");
    assert_eq!(t.read("main.txt"), "upstream\n");
}

#[test]
fn head_is_the_commit_of_the_monorepo() {
    let t = Test::workspace("b");

    assert_eq!(t.head(), t.tip("main"));
    assert_eq!(t.status(), ["## main...origin/main"]);
}

#[test]
fn mapped_folders_are_shown_at_their_keys() {
    let t = Test::workspace("b");

    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.read(".modules/a/lib.txt"), "a\n");
    assert_eq!(t.read(".workspace/README.md"), "ws\n");
    assert_eq!(t.read(".workspace/docs/README.md"), "docs\n");
    assert!(!t.exists("projects"));
}

#[test]
fn log_follows_a_mapped_file() {
    let t = Test::workspace("b");

    assert_eq!(
        t.git("log --format=%H -- .modules/a/lib.txt"),
        t.tip("main")
    );
}

#[test]
fn old_commit_is_checked_out_in_the_layout_of_the_workspace() {
    let t = Test::workspace("b");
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

    t.clone("projects/b -c workspace.test=yes --no-tags");

    assert_eq!(t.git("config workspace.test"), "yes");
    assert_eq!(t.git("config remote.ws@origin.tagOpt"), "--no-tags");
}

#[test]
fn enable_in_a_workspace_writes_the_hooks_and_settings_again() {
    let t = Test::workspace("b");
    let hook = t.workspace.join(".git/hooks/reference-transaction");

    std::fs::remove_file(&hook).unwrap();
    t.git("config --unset remote.origin.receivepack");

    let listed = t.says("ws enable --yes");

    assert!(listed.contains("git ws is already enabled for this clone"));
    assert!(listed.contains("  git config remote.origin.receivepack "));
    assert!(listed.contains("  # the hooks of the workspace are written"));
    assert!(!listed.contains("checkout.defaultRemote"));
    assert!(hook.exists());
    assert_eq!(
        t.git("ws enable"),
        "git ws is already enabled for this clone"
    );
    t.write("main.txt", "b2\n");
    t.commit("after enable");
    t.git("push -q");
    t.assert_settled();
}

#[test]
fn completions_are_for_git_ws_without_the_hidden_commands() {
    let t = Test::workspace("b");
    let bash = t.git("ws completions bash");
    let fish = t.git("ws completions fish");
    let zsh = t.git("ws completions zsh");

    // Git's completion for bash looks for the function _git_ws.
    assert!(bash.contains("_git_ws() {"));
    assert!(bash.contains("-o default git-ws\n"));
    assert!(fish.contains("complete -c git-ws "));
    assert!(zsh.starts_with("#compdef git-ws"));

    for script in [bash, fish, zsh] {
        assert!(script.contains("restore"));
        assert!(!script.contains("git-hook"));
    }
}

#[test]
fn commands_say_when_they_are_not_in_a_workspace() {
    let mut t = Test::new();

    t.workspace = t.src.clone();

    assert!(t.fails("ws status").contains("not enabled"));
    assert!(t.fails("ws switch projects/b").contains("git ws enable"));
}
