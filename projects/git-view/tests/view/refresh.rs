use crate::common::{Test, VIEW_B};

/// A view.toml that maps projects/c where VIEW_B maps flake.lock.
fn c_for_lock() -> String {
    VIEW_B.replace(
        "\"flake.lock\" = \"flake.lock\"\n",
        "\".modules/c\" = \"projects/c\"\n",
    )
}

/// A view of projects/b that was laid out again by an edited view.toml.
fn refreshed() -> Test {
    let t = Test::view("b");

    t.write("view.toml", &c_for_lock());
    t.git("view refresh");

    t
}

#[test]
fn refresh_lays_the_view_out_by_the_edited_view_toml() {
    let t = refreshed();

    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    assert!(!t.exists("flake.lock"));
    assert_eq!(t.read(".workspace/docs/README.md"), "docs\n");
}

#[test]
fn refresh_changes_only_view_toml_for_git() {
    let t = refreshed();

    assert_eq!(t.status(), ["## main...origin/main", " M view.toml"]);
}

#[test]
fn refresh_refuses_a_mapping_to_nothing() {
    let t = Test::view("b");

    t.write("view.toml", &format!("{VIEW_B}\"x\" = \"nope\"\n"));

    assert!(t.fails("view refresh").contains("nope"));
    assert!(t.exists("flake.lock"));
}

#[test]
fn refresh_says_when_nothing_changed() {
    let t = Test::view("b");

    assert!(t.says("view refresh").contains("already match"));
}

#[test]
fn show_lists_the_project_and_its_folders() {
    let t = Test::view("b");
    let listing = t.git("view show");

    assert!(listing.contains("projects/b on main"), "{listing}");
    assert!(listing.contains("from projects/a"), "{listing}");
}

#[test]
fn show_says_when_view_toml_was_edited() {
    let t = Test::view("b");

    t.write("view.toml", &c_for_lock());

    let listing = t.git("view show");

    assert!(listing.contains("not there yet"), "{listing}");
    assert!(listing.contains("Run `git view refresh`"), "{listing}");
}

#[test]
fn pushed_change_of_the_mappings_only_changes_view_toml() {
    let t = refreshed();

    t.commit("show c");
    t.git("push -q");

    assert_eq!(t.changed(), ["projects/b/view.toml"]);
    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    t.assert_settled();
}

#[test]
fn edit_through_a_new_mapping_is_pushed_to_its_place() {
    let t = refreshed();

    t.commit("show c");
    t.write(".modules/c/secret.txt", "c2\n");
    t.commit("edit c");
    t.git("push -q");

    assert_eq!(t.changed(), ["projects/c/secret.txt"]);
    t.assert_settled();
}

#[test]
fn view_toml_can_be_committed_without_a_refresh() {
    let t = Test::view("b");

    t.write("view.toml", &c_for_lock());
    t.write("main.txt", "b2\n");
    t.commit("both");
    t.git("push -q");

    assert_eq!(t.changed(), ["projects/b/main.txt", "projects/b/view.toml"]);
    t.git("view refresh");
    assert_eq!(t.read(".modules/c/secret.txt"), "c\n");
    t.assert_settled();
}

#[test]
fn view_toml_that_maps_nothing_cannot_be_pushed() {
    let t = Test::view("b");

    t.write("view.toml", &format!("{VIEW_B}\"x\" = \"nope\"\n"));
    t.commit("broken");

    assert!(t.fails("push").contains("nope"));
}
