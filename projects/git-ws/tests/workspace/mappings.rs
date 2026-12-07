use crate::common::{ACTION, LOCATION, Test, VIEW, WORKSPACE_B};

/// A .workspace.toml that maps projects/c where WORKSPACE_B maps flake.lock.
fn c_for_lock() -> String {
    WORKSPACE_B.replace(
        "\"flake.lock\" = \"flake.lock\"\n",
        "\".modules/c\" = \"projects/c\"\n",
    )
}

/// A workspace of projects/b that was laid out again by an edited .workspace.toml.
fn laid_out_again() -> Test {
    let t = Test::workspace("b");

    t.write(".workspace.toml", &c_for_lock());
    t.git("ws switch .");

    t
}

#[test]
fn switch_here_lays_the_workspace_out_by_the_edited_workspace_toml() {
    let t = laid_out_again();

    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    assert!(!t.exists("flake.lock"));
    assert_eq!(t.read(".workspace/docs/README.md"), "docs\n");
}

#[test]
fn switch_here_changes_only_workspace_toml_for_git() {
    let t = laid_out_again();

    assert_eq!(t.status(), ["## main...origin/main", " M .workspace.toml"]);
}

#[test]
fn switch_here_refuses_a_mapping_to_nothing() {
    let t = Test::workspace("b");

    t.write(
        ".workspace.toml",
        &format!("{WORKSPACE_B}\"x\" = \"nope\"\n"),
    );

    assert!(t.fails("ws switch .").contains("nope"));
    assert!(t.exists("flake.lock"));
}

#[test]
fn switch_here_says_when_nothing_changed() {
    let t = Test::workspace("b");

    assert!(t.says("ws switch .").contains("nothing has changed"));

    // Without a view it is the one that is shown, from any folder.
    assert!(
        t.says("-C .modules/a ws switch")
            .contains("nothing has changed")
    );
    t.write(".workspace.toml", &c_for_lock());
    t.git("-C .modules/a ws switch");
    assert_eq!(t.oplog(ACTION)[0], "switch /projects/b");
    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
}

#[test]
fn show_lists_the_project_and_its_folders() {
    let t = Test::workspace("b");
    let listing = t.git("ws status");

    let first = listing.lines().next().unwrap();

    assert!(
        first.ends_with(&format!(" /projects/b  {}  main", &t.head()[..7])),
        "{listing}"
    );
    assert!(listing.contains("from /projects/a"), "{listing}");
}

#[test]
fn colors_are_from_the_git_config_and_follow_color_ui() {
    let t = Test::workspace("b");

    t.git("config color.ws.hash blue");
    t.git("config color.status.localBranch red");
    assert!(!t.git("ws status").contains('\x1b'));

    let Some(listing) = t.at_terminal("ws status", "") else {
        return;
    };

    assert!(listing.starts_with("\x1b[34m"), "{listing:?}");
    assert!(listing.contains("\x1b[31mmain\x1b[0m"), "{listing:?}");

    t.git("config color.ui always");
    assert!(t.git("ws status").starts_with("\x1b[34m"));

    t.git("config color.ui false");
    assert!(!t.at_terminal("ws status", "").unwrap().contains('\x1b'));
}

#[test]
fn pushed_change_of_the_mappings_only_changes_workspace_toml() {
    let t = laid_out_again();

    t.commit("show c");
    t.git("push -q");

    assert_eq!(t.changed(), ["projects/b/.workspace.toml"]);
    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    t.assert_settled();
}

#[test]
fn edit_through_a_new_mapping_is_pushed_to_its_place() {
    let t = laid_out_again();

    t.commit("show c");
    t.write(".modules/c/secret.txt", "c2\n");
    t.commit("edit c");
    t.git("push -q");

    assert_eq!(t.changed(), ["projects/c/secret.txt"]);
    t.assert_settled();
}

#[test]
fn workspace_toml_can_be_committed_without_a_new_layout() {
    let t = Test::workspace("b");

    t.write(".workspace.toml", &c_for_lock());
    t.write("main.txt", "b2\n");
    t.commit("both");
    t.git("push -q");

    assert_eq!(
        t.changed(),
        ["projects/b/.workspace.toml", "projects/b/main.txt"]
    );
    t.git("ws switch .");
    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    t.assert_settled();
}

#[test]
fn workspace_toml_that_maps_nothing_cannot_be_committed() {
    let t = Test::workspace("b");

    t.write(
        ".workspace.toml",
        &format!("{WORKSPACE_B}\"x\" = \"nope\"\n"),
    );
    t.git("add -A");

    assert!(t.fails("commit -q -m broken").contains("nope"));
}

#[test]
fn workspace_toml_with_an_unknown_key_cannot_be_committed() {
    let t = Test::workspace("b");

    t.write(".workspace.toml", &format!("typo = 1\n{WORKSPACE_B}"));
    t.git("add -A");

    assert!(t.fails("commit -q -m typo").contains("typo"));
}

#[test]
fn switch_to_the_view_before_takes_a_new_layout_back() {
    let t = laid_out_again();

    assert!(t.says("ws switch -").contains("ask for other mappings"));
    assert!(t.exists("flake.lock"));
    assert!(!t.exists(".modules/c"));
    assert_eq!(t.status(), ["## main...origin/main", " M .workspace.toml"]);

    // The location is the same in all three, and each switch showed another view of it.
    let views = t.oplog(VIEW);

    assert_eq!(t.oplog(LOCATION), ["/projects/b"; 3]);
    assert_eq!(views[0], views[2]);
    assert_ne!(views[0], views[1]);

    t.git("ws switch -");

    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    assert!(!t.exists("flake.lock"));
}

#[test]
fn status_lists_what_the_edited_files_would_change() {
    let t = Test::workspace("b");

    t.write(".workspace.toml", &c_for_lock());

    let listing = t.git("ws status");

    assert!(listing.contains("the mappings have changed"));
    assert!(listing.contains("\n- flake.lock"));
    assert!(listing.contains("\n+ .modules/c"));
    assert!(listing.contains("from /projects/c"));

    t.write(".workspace.toml", "[mappings\n");
    assert!(t.git("ws status").contains("the mappings cannot be read"));
    assert!(!t.git("ws status").contains("\n- "));
}

#[test]
fn mapping_takes_a_path_from_the_top_of_the_monorepo() {
    let t = Test::workspace("b");

    t.write(
        ".workspace.toml",
        &c_for_lock().replace("\"projects/c\"", "\"/projects/c\""),
    );
    t.git("ws switch .");

    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
}

#[test]
fn local_file_adds_mappings_in_one_checkout() {
    let t = Test::two_workspaces();

    t.write(".git/info/exclude", ".workspace.local.toml\n");
    t.write(
        ".workspace.local.toml",
        "[mappings]\n\".modules/c\" = \"/projects/c\"\n",
    );
    t.git("ws switch .");
    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    assert!(t.exists("flake.lock"));
    assert!(t.git("ws status").contains("from /projects/c  local"));
    assert!(!t.git("ws status").contains("from /projects/a  local"));

    t.git("ws switch projects/c");
    assert!(!t.exists(".workspace.local.toml"));

    t.git("ws switch projects/b");
    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");

    t.write(".modules/c/secret.txt", "c2\n");
    t.commit("through the local mapping");
    t.git("push -q");
    assert_eq!(t.changed(), ["projects/c/secret.txt"]);
}

#[test]
fn local_file_cannot_map_a_path_that_is_mapped_already() {
    let t = Test::workspace("b");

    t.write(
        ".workspace.local.toml",
        "[mappings]\n\".modules/a\" = \"/projects/c\"\n",
    );

    assert!(t.fails("ws switch .").contains(".modules/a"));
    assert_eq!(t.read(".modules/a/lib.txt"), "a\n");
}

#[test]
fn switch_takes_a_path_from_the_current_folder() {
    let t = Test::two_workspaces();

    assert!(
        t.fails("ws switch ..")
            .contains("leads out of this checkout")
    );
    t.git("ws switch *");
    t.git("-C projects ws switch ./c");
    assert_eq!(t.read("secret.txt"), "c\n");
    assert_eq!(t.oplog(ACTION)[0], "switch /projects/c");
}

#[test]
fn switch_takes_a_path_through_a_mapping_of_the_workspace() {
    let t = Test::two_workspaces();

    t.write(".workspace.toml", &c_for_lock());
    t.git("ws switch .");

    // A dot is the current folder, which a mapping shows here.
    t.git("-C .modules/c ws switch .");
    assert_eq!(t.read("secret.txt"), "c\n");
    assert_eq!(t.oplog(LOCATION)[0], "/projects/c");
}

#[test]
fn switch_lays_the_project_out_by_a_workspace_toml_that_is_not_committed() {
    let t = Test::workspace("b");

    t.git("ws switch *");
    t.write("projects/b/.workspace.toml", &c_for_lock());
    t.git("ws switch projects/b");
    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    assert_eq!(t.status(), ["## main...origin/main", " M .workspace.toml"]);
}
