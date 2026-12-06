use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::process::Command;

use crate::common::{ACTION, HEAD, LOCATION, REV, TIME, Test, VIEW, WORKSPACE_B};

#[test]
fn switch_shows_another_project() {
    let t = Test::two_workspaces();

    t.git("ws switch projects/c");

    assert_eq!(t.read("secret.txt"), "c\n");
    assert_eq!(t.read(".modules/a/lib.txt"), "a\n");
    assert!(!t.exists("main.txt"));
    t.assert_settled();
}

#[test]
fn switch_refuses_a_project_with_a_broken_workspace_toml() {
    let t = Test::two_workspaces();

    assert!(t.fails("ws switch projects/d").contains("nope"));
    assert_eq!(t.read("main.txt"), "b\n");
}

#[test]
fn switch_refuses_a_folder_without_workspace_toml() {
    let t = Test::two_workspaces();

    assert!(
        t.fails("ws switch projects/a")
            .contains("no .workspace.toml")
    );
}

#[test]
fn star_shows_the_whole_monorepo() {
    let t = Test::two_workspaces();

    t.git("ws switch *");

    assert_eq!(t.read("README.md"), "root\n");
    assert_eq!(t.read("projects/b/main.txt"), "b\n");
    assert!(!t.exists(".modules"));
    assert_eq!(t.status(), ["## main...origin/main"]);

    // `stop` is another name for it, and the op log has it as the switch it is.
    t.git("ws switch -");
    t.git("ws stop");
    assert!(t.exists("projects/b/main.txt"));
    assert_eq!(t.oplog(ACTION)[0], "switch *");
}

/// A workspace of projects/c after a switch from projects/b, where one commit was not pushed.
fn checked_out_with_a_commit() -> Test {
    let t = Test::two_workspaces();

    t.write("main.txt", "b2\n");
    t.commit("local");
    t.git("ws switch projects/c");

    t
}

#[test]
fn commit_that_is_not_pushed_comes_along() {
    let t = checked_out_with_a_commit();

    assert_eq!(t.subjects(1), ["local"]);
    assert_eq!(t.status(), ["## main...origin/main [ahead 1]"]);
}

#[test]
fn commit_from_another_project_is_pushed_from_this_one() {
    let t = checked_out_with_a_commit();

    t.git("push -q");

    assert_eq!(t.changed(), ["projects/b/main.txt"]);
    t.assert_settled();
}

/// What a command says that would take apart a commit which projects/c shows a part of.
const OUTSIDE_C: &str = "changes files outside of the workspace `/projects/c`\n  switch to a workspace which shows all the files, or stop the workspace with `git ws stop`\n  to see the files: git --no-replace-objects show --stat ";

#[test]
fn rebase_of_a_commit_that_the_view_shows_a_part_of_is_refused() {
    let t = checked_out_with_a_commit();

    // Nothing is made again while the branch is up to date.
    t.git("pull -q --rebase");
    t.upstream("README.md", "root2\n");

    let refused = t.fails("pull --rebase");

    assert!(refused.contains(OUTSIDE_C), "{refused}");
    assert!(!t.exists(".git/rebase-merge"));
    assert_eq!(t.subjects(1), ["local"]);

    // The view that shows the file rebases it.
    t.git("ws switch projects/b");
    t.git("pull -q --rebase");
    t.git("push -q");

    assert_eq!(t.pushed_subjects(2), ["local", "upstream"]);
    assert_eq!(t.pushed("projects/b/main.txt"), "b2");
    t.assert_settled();
}

#[test]
fn reset_behind_a_commit_that_the_view_shows_a_part_of_is_refused() {
    let t = checked_out_with_a_commit();

    for reset in ["reset HEAD~", "reset --soft HEAD~", "reset --hard HEAD~"] {
        let refused = t.fails(reset);

        assert!(refused.contains(OUTSIDE_C), "{refused}");
        assert_eq!(t.subjects(1), ["local"]);

        t.git("reset -q --hard");
        assert_eq!(t.status(), ["## main...origin/main [ahead 1]"]);
    }

    // The view that shows the file takes the commit apart.
    t.git("ws switch projects/b");
    t.git("reset -q HEAD~");
    assert_eq!(t.status(), ["## main...origin/main", " M main.txt"]);
}

#[test]
fn branch_cannot_move_onto_a_commit_that_was_never_in_the_view() {
    let t = Test::two_workspaces();

    // A commit made on the whole monorepo and dropped there has no stand-in in any view.
    t.git("ws switch *");
    t.write("a", "");
    t.commit("added a");

    let dropped = t.head();

    t.git("reset -q --hard HEAD~");
    t.git("ws switch projects/b");
    t.write(".env", "b-env\n");

    for onto in ["rebase", "merge --ff-only", "reset --hard"] {
        let refused = t.fails(&format!("{onto} {dropped}"));

        assert!(
            refused.contains("cannot be shown in the workspace `/projects/b`"),
            "{refused}"
        );

        // A merge and a reset have written the files of the monorepo by then.
        t.git("reset -q --hard");
        assert!(!t.exists("projects"));
        assert_eq!(t.read("main.txt"), "b\n");
        assert_eq!(t.read(".env"), "b-env\n");
        assert_eq!(t.status(), ["## main...origin/main", "?? .env"]);
    }

    t.git("ws switch *");
    t.git(&format!("merge -q --ff-only {dropped}"));
    assert!(t.exists("a"));
}

#[test]
fn amend_of_a_commit_that_the_view_shows_a_part_of_is_refused() {
    let t = Test::two_workspaces();

    t.write("main.txt", "b2\n");
    t.write(".modules/a/lib.txt", "a2\n");
    t.commit("local");
    t.git("ws switch projects/c");

    let refused = t.fails("commit --amend -m better");

    assert!(refused.contains(OUTSIDE_C), "{refused}");
    assert_eq!(t.subjects(1), ["local"]);
    assert_eq!(t.status(), ["## main...origin/main [ahead 1]"]);

    t.git("push -q");
    assert_eq!(t.pushed("projects/b/main.txt"), "b2");
    assert_eq!(t.pushed("projects/a/lib.txt"), "a2");
}

#[test]
fn hook_of_the_user_is_not_written_over() {
    let t = Test::two_workspaces();
    let own = "#!/bin/sh\nexit 0\n";

    t.write(".git/hooks/prepare-commit-msg", own);

    assert!(t.fails("ws switch projects/c").contains("has its own hook"));
    assert_eq!(t.read(".git/hooks/prepare-commit-msg"), own);
    assert_eq!(t.read("main.txt"), "b\n");
}

#[test]
fn cherry_pick_of_a_commit_that_the_view_shows_a_part_of_is_refused() {
    let t = Test::two_workspaces();
    let both = [
        ("projects/c/secret.txt", "c2\n"),
        ("projects/b/main.txt", "b2\n"),
    ];

    t.upstream_files(&both);
    t.git("fetch -q");

    let refused = t.fails("cherry-pick origin/main");

    assert!(
        refused.contains("changes files outside of the workspace `/projects/b`"),
        "{refused}"
    );

    t.git("cherry-pick --abort");
    assert_eq!(t.status(), ["## main...origin/main [behind 1]"]);
    assert_eq!(t.read("main.txt"), "b\n");
}

#[test]
fn revert_of_a_commit_that_the_view_shows_a_part_of_is_refused() {
    let t = Test::two_workspaces();
    let both = [
        ("projects/c/secret.txt", "c2\n"),
        ("projects/b/main.txt", "b2\n"),
    ];

    t.upstream_files(&both);
    t.git("pull -q");

    let refused = t.fails("revert --no-edit HEAD");

    assert!(
        refused.contains("changes files outside of the workspace `/projects/b`"),
        "{refused}"
    );

    t.git("reset --merge");
    assert_eq!(t.status(), ["## main...origin/main"]);
    assert_eq!(t.read("main.txt"), "b2\n");

    // A commit that only changes what the view shows is reverted as always.
    t.upstream("projects/b/main.txt", "b3\n");
    t.git("pull -q");
    t.git("revert --no-edit HEAD");
    assert_eq!(t.read("main.txt"), "b2\n");
}

#[test]
fn commit_made_on_the_whole_monorepo_is_pushed_as_it_is() {
    let t = Test::two_workspaces();

    t.git("ws switch *");
    t.write("projects/c/secret.txt", "c2\n");
    t.commit("whole");

    let made = t.head();

    t.git("push -q");

    assert_eq!(t.tip("main"), made);
}

#[test]
fn commit_made_on_the_whole_monorepo_comes_along_into_a_workspace() {
    let t = Test::two_workspaces();

    t.git("ws switch *");
    t.write("projects/c/secret.txt", "c2\n");
    t.commit("whole");
    t.git("ws switch projects/b");

    assert_eq!(t.subjects(1), ["whole"]);
    assert!(!t.exists("projects"));
    t.git("push -q");
    assert_eq!(t.pushed("projects/c/secret.txt"), "c2");
    t.assert_settled();
}

/// A workspace of projects/b with a changed file, an untracked file, and an untracked file in a
/// folder that projects/c maps too.
fn with_work() -> Test {
    let t = Test::two_workspaces();

    t.write("main.txt", "b-work\n");
    t.write(".env", "b-env\n");
    t.write(".modules/a/.env", "a-env\n");

    t
}

#[test]
fn work_that_is_not_committed_leaves_with_its_project() {
    let t = with_work();

    t.git("ws switch projects/c");

    assert!(!t.exists("main.txt"));
    assert!(!t.exists(".env"));
    assert_eq!(t.status(), ["## main...origin/main", "?? .modules/a/.env"]);
}

#[test]
fn work_that_is_not_committed_comes_back_with_its_project() {
    let t = with_work();

    t.git("ws switch projects/c");
    t.git("ws switch projects/b");

    assert_eq!(t.read("main.txt"), "b-work\n");
    assert_eq!(t.read(".env"), "b-env\n");
    assert_eq!(
        t.status()[1..],
        [" M main.txt", "?? .env", "?? .modules/a/.env"]
    );
}

#[test]
fn work_goes_to_its_place_in_the_whole_monorepo() {
    let t = with_work();

    t.git("ws switch *");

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

    t.git("ws switch projects/c");
    t.write("secret.txt", "c-work\n");
    t.git("ws switch *");

    assert_eq!(t.read("projects/b/main.txt"), "b-work\n");
    assert_eq!(t.read("projects/c/secret.txt"), "c-work\n");
}

#[test]
fn file_that_was_only_touched_does_not_stop_a_switch() {
    let t = Test::two_workspaces();

    t.write("main.txt", "b\n");
    t.git("ws switch projects/c");

    assert_eq!(t.status(), ["## main...origin/main"]);
}

/// The whole monorepo with staged, changed and untracked files. A switch to projects/c then
/// fails late, after the files were changed, because the staged change removes the project.
fn switch_that_fails() -> (Test, Vec<String>, String) {
    let t = Test::two_workspaces();

    t.git("ws switch *");
    t.write("projects/b/main.txt", "b-work\n");
    t.write("projects/b/.env", "b-env\n");
    t.write("projects/b/new.txt", "new\n");
    t.git("add -N projects/b/new.txt");
    t.git("rm -q -r projects/c");

    let status = t.status();
    let refs = t.git("for-each-ref");

    assert!(
        t.fails("ws switch projects/c")
            .contains("putting everything back")
    );

    (t, status, refs)
}

#[test]
fn failed_switch_puts_files_and_refs_back() {
    let (t, status, refs) = switch_that_fails();

    assert_eq!(t.status(), status);
    assert_eq!(t.git("for-each-ref"), refs);
    assert_eq!(t.read("projects/b/main.txt"), "b-work\n");
    assert_eq!(t.read("projects/b/.env"), "b-env\n");
    assert!(!t.exists(".git/ws-parked"));
}

#[test]
fn workspace_works_after_a_failed_switch() {
    let (t, _, _) = switch_that_fails();

    t.git("ws switch projects/b");

    assert_eq!(t.read("main.txt"), "b-work\n");
    assert_eq!(t.read(".env"), "b-env\n");
}

#[test]
fn empty_folder_goes_with_its_project() {
    let t = Test::two_workspaces();

    std::fs::create_dir_all(t.workspace.join("empty")).unwrap();
    std::fs::create_dir_all(t.workspace.join("deep/er/empty")).unwrap();
    std::fs::create_dir_all(t.workspace.join(".modules/a/empty")).unwrap();

    t.git("ws switch projects/c");

    assert!(!t.exists("empty"));
    assert!(!t.exists("deep"));
    assert!(t.exists(".modules/a/empty"));

    t.git("ws switch projects/b");

    assert!(t.exists("empty"));
    assert!(t.exists("deep/er/empty"));
    assert!(t.exists(".modules/a/empty"));

    t.git("ws switch *");

    assert!(t.exists("projects/b/empty"));
    assert!(t.exists("projects/b/deep/er/empty"));
    assert!(t.exists("projects/a/empty"));
    assert!(!t.exists("empty"));
    assert!(!t.exists(".modules"));
}

/// Kills `git ws switch projects/c` with `kill -9` when it starts the git command whose
/// arguments match `pattern`, then checks that `git ws repair` puts everything back.
fn kill_switch_at(pattern: &str) {
    let t = Test::two_workspaces();

    t.write("local.txt", "local\n");
    t.commit("local");
    t.write("main.txt", "b-work\n");
    t.write(".env", "b-env\n");
    t.write("new.txt", "new\n");
    t.git("add -N new.txt");

    let status = t.status();
    let refs = t.git("for-each-ref");
    let old = std::env::var_os("PATH").unwrap();
    let git = std::env::split_paths(&old)
        .map(|folder| folder.join("git"))
        .find(|git| git.is_file())
        .unwrap();
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in {pattern}) kill -9 $PPID; exit 1 ;; esac\nexec {} \"$@\"\n",
        git.display()
    );
    let folder = t.tmp().join("kill");

    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("git"), script).unwrap();
    std::fs::set_permissions(folder.join("git"), Permissions::from_mode(0o755)).unwrap();

    // Git puts its own folder first on the PATH of `git ws`. Started by itself, the program
    // finds the script above as its git.
    let mut switch = Command::new(env!("CARGO_BIN_EXE_git-ws"));

    switch
        .args(["switch", "projects/c"])
        .current_dir(&t.workspace);

    for (name, value) in t.command(&t.workspace, &[]).get_envs() {
        switch.env(name, value.unwrap());
    }

    let folders = std::iter::once(folder).chain(std::env::split_paths(&old));

    switch.env("PATH", std::env::join_paths(folders).unwrap());

    assert_eq!(switch.output().unwrap().status.signal(), Some(9));
    assert!(t.exists(".git/ws-switch"));
    assert!(t.fails("fetch origin").contains("did not finish"));
    assert!(t.fails("ws status").contains("git ws repair"));

    t.git("ws repair");

    assert_eq!(t.status(), status);
    assert_eq!(t.git("for-each-ref"), refs);
    assert_eq!(t.read("main.txt"), "b-work\n");
    assert_eq!(t.read(".env"), "b-env\n");
    assert!(!t.exists(".git/ws-switch"));
    assert!(!t.exists(".git/ws-parked"));

    t.git("ws switch projects/c");

    assert_eq!(t.read("secret.txt"), "c\n");
}

#[test]
fn switch_killed_before_the_branches_move_is_undone() {
    kill_switch_at("*\"notes --ref\"*");
}

#[test]
fn switch_killed_before_the_files_change_is_undone() {
    kill_switch_at("*\"reset -q --hard\"");
}

#[test]
fn switch_killed_after_the_files_changed_is_undone() {
    kill_switch_at("*\"reset -q\"");
}

#[test]
fn switch_goes_back_to_the_view_that_was_shown_before() {
    let t = Test::two_workspaces();

    assert!(t.fails("ws switch -").contains("no previous view"));
    t.git("ws switch projects/c");
    t.git("ws switch *");

    assert_eq!(t.oplog(LOCATION), ["*", "/projects/c", "/projects/b"]);
    assert_eq!(t.oplog(ACTION)[..2], ["switch *", "switch /projects/c"]);

    // A line names its entry, then has the view, the commit, the branch, the time and the action.
    let lines = t.lines("ws op log");
    let view = &t.oplog(VIEW)[2];
    let rev = &t.head()[..7];

    assert!(
        lines[2].starts_with(&format!(
            "@{{2}}  {} /projects/b  {rev}  main  ",
            &view[..7]
        )),
        "{lines:?}"
    );
    assert!(lines[0].starts_with("@{0}  *  "), "{lines:?}");
    assert!(lines[0].ends_with(" ago  switch *"), "{lines:?}");
    assert_eq!(lines[0].find(rev), lines[2].find(rev));

    // A dash is the view before this one, and a second dash goes forth again.
    t.git("ws switch -");
    assert_eq!(t.read("secret.txt"), "c\n");
    t.git("ws switch -");
    assert!(t.exists("projects/b/main.txt"));
    assert_eq!(
        t.oplog(LOCATION),
        ["*", "/projects/c", "*", "/projects/c", "/projects/b"]
    );
    assert_eq!(t.oplog(ACTION)[0], "switch -");

    // The hash of a view shows that view again, and git prints what it is.
    t.git(&format!("ws switch {}", &view[..7]));
    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.oplog(VIEW)[0], *view);
    assert!(
        t.git(&format!("cat-file -p {view}"))
            .starts_with("location = \"/projects/b\"\n")
    );

    // A number counts the changes of the view back.
    t.git("ws switch -2");
    assert_eq!(t.read("secret.txt"), "c\n");
    t.assert_settled();
}

#[test]
fn undo_steps_back_and_redo_steps_forward_again() {
    let t = Test::two_workspaces();
    let shown = || t.oplog(LOCATION)[0].clone();

    t.git("ws switch projects/c");
    t.git("ws switch *");

    t.git("ws op undo");
    assert_eq!(shown(), "/projects/c");
    t.git("ws op undo");
    assert_eq!(shown(), "/projects/b");
    assert_eq!(t.read("main.txt"), "b\n");
    assert!(t.fails("ws op undo").contains("nothing to undo"));

    t.git("ws op redo");
    assert_eq!(shown(), "/projects/c");

    // An undo names the entry it went back to by where that entry is now.
    assert_eq!(
        t.oplog(ACTION)[..3],
        ["op redo @{4}", "op undo @{5}", "op undo @{4}"]
    );
    assert_eq!(t.oplog(LOCATION)[4], "/projects/c");

    t.git("ws op redo");
    assert_eq!(shown(), "*");
    assert!(t.fails("ws op redo").contains("nothing to redo"));

    // Anything else ends the undos.
    t.git("ws op undo");
    assert_eq!(shown(), "/projects/c");
    t.git("ws switch projects/b");
    assert!(t.fails("ws op redo").contains("nothing to redo"));
    t.assert_settled();
}

#[test]
fn op_log_prints_records_for_a_script() {
    let t = Test::workspace("b");

    t.git("ws switch *");

    let records = t.git("ws op log --porcelain");
    let fields: Vec<&str> = records.lines().next().unwrap().split('\t').collect();

    assert_eq!(fields[..REV], ["0", "*", "*"]);
    assert_eq!(fields[REV], t.head());
    assert_eq!(fields[HEAD], "refs/heads/main");
    assert!(fields[TIME].parse::<u64>().is_ok());
    assert_eq!(fields[ACTION], "switch *");

    assert_eq!(t.git("ws op log --porcelain -z").matches('\0').count(), 2);
    assert_eq!(t.lines("ws op log -n 1").len(), 1);
    assert!(
        t.git("ws op log --date=unix --max-count=1")
            .ends_with(&format!("  {}  switch *", fields[TIME]))
    );
    assert!(!t.git("ws op log").contains('\x1b'));
    assert!(t.git("ws op log --color=always").contains("\x1b[32mmain"));

    // Git lists the log too, because it is the reflog of a ref.
    assert!(
        t.git("reflog show refs/ws/state")
            .contains("refs/ws/state@{0}: switch *")
    );
}

#[test]
fn op_log_has_the_commit_that_a_push_makes() {
    let t = Test::workspace("b");

    t.write("main.txt", "b2\n");
    t.commit("not pushed");

    // The hook of the commit wrote the entry.
    assert!(
        t.git("reflog show refs/ws/state")
            .ends_with("refs/ws/state@{0}: commit")
    );

    // Git does not show the commit of the push before the push.
    let commit = t.oplog(REV)[0].clone();

    assert!(t.lines("ws status")[0].ends_with(&format!("  {}  main", &commit[..7])));
    assert_ne!(t.head(), commit);
    t.git("push -q");
    assert_eq!(t.head(), commit);
    assert_eq!(t.oplog(ACTION), ["commit"]);
}

#[test]
fn op_log_lists_past_a_branch_that_cannot_be_pushed() {
    let t = Test::workspace("b");

    t.write(
        ".workspace.toml",
        &format!("{WORKSPACE_B}\"x\" = \"nope\"\n"),
    );
    t.commit("maps nothing");
    t.git("branch broken");

    // Git has no hook for a reset, so the next command that reads the log writes its entry.
    t.git("reset -q --hard HEAD~1");
    assert_eq!(t.oplog(ACTION), ["reset", "commit"]);
    assert_eq!(t.oplog(REV)[0], t.head());
}

#[test]
fn op_restore_checks_a_commit_out_without_its_branch_that_has_moved_on() {
    let t = Test::workspace("b");
    let pushed = t.head();

    // A new clone has no entry until a command looks at what it shows.
    t.git("ws status");
    t.write("main.txt", "b2\n");
    t.commit("not pushed");

    assert!(t.says("ws op restore @{1}").contains("main is not on"));
    assert_eq!(t.head(), pushed);
    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.status(), ["## HEAD (no branch)"]);

    // A dash is the entry before the newest, so a second restore goes forth again.
    t.git("ws op restore -");
    assert_eq!(t.read("main.txt"), "b2\n");
    assert_eq!(t.status(), ["## main...origin/main [ahead 1]"]);
    assert_eq!(t.oplog(ACTION)[..2], ["op restore -", "op restore @{1}"]);
}

#[test]
fn op_restore_of_a_commit_that_is_not_pushed_and_has_no_branch_needs_the_whole_monorepo() {
    let t = Test::new();

    // With a .workspace.toml at the root, a commit of the monorepo has one at its top too.
    t.upstream(".workspace.toml", "[mappings]\n");
    t.clone("projects/b");
    t.write("main.txt", "b2\n");
    t.commit("one");
    t.write("main.txt", "b3\n");
    t.commit("two");

    assert!(t.fails("ws op restore @{1}").contains("cannot be shown"));
    assert_eq!(t.read("main.txt"), "b3\n");
    assert_eq!(t.status(), ["## main...origin/main [ahead 2]"]);

    t.git("ws switch *");
    t.git("ws op restore @{2}");
    assert_eq!(t.read("main.txt"), "b2\n");

    // The branch of the entry has moved on, so its commit comes back without a branch.
    assert_eq!(t.status(), ["## HEAD (no branch)"]);

    // The whole monorepo has no mappings that its files could ask to change.
    assert!(!t.says("ws op restore -").contains("other mappings"));
    assert_eq!(t.read("projects/b/main.txt"), "b3\n");
}

#[test]
fn signed_commit_that_is_not_pushed_keeps_its_hash() {
    let t = Test::workspace("b");
    let key = t.tmp().join("key");
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ecdsa", "-N", "", "-f"])
        .arg(&key)
        .status();

    if !made.is_ok_and(|status| status.success()) {
        eprintln!("skipped, because ssh-keygen is not installed");

        return;
    }

    // A key of this kind signs the same commit differently each time.
    t.git("config gpg.format ssh");
    t.git(&format!("config user.signingkey {}.pub", key.display()));
    t.write("main.txt", "b2\n");
    t.git("add -A");
    t.git("commit -q -S -m signed");

    assert_eq!(t.oplog(REV), t.oplog(REV));
    assert_eq!(t.oplog(REV).len(), 1);
}

#[test]
fn op_restore_brings_the_commit_and_the_branch_back() {
    let t = Test::two_workspaces();
    let old = t.head();

    t.git("ws status");
    t.write("main.txt", "b2\n");
    t.commit("more");
    t.git("push -q");

    let new = t.head();

    t.git("ws switch projects/c");
    t.git("ws op restore @{2}");
    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.head(), old);
    assert_eq!(t.status(), ["## HEAD (no branch)"]);

    t.git("ws op restore -");
    assert_eq!(t.read("secret.txt"), "c\n");
    assert_eq!(t.head(), new);
    assert_eq!(t.status(), ["## main...origin/main"]);
}

#[test]
fn another_commit_wants_the_changes_committed_first() {
    let t = Test::two_workspaces();

    t.git("ws status");
    t.git("checkout -q -b topic");
    t.write("main.txt", "topic\n");
    t.commit("on topic");
    t.write("main.txt", "not committed\n");

    // A branch on another commit, and an entry of the op log with another commit.
    for other in ["switch main:projects/c", "op restore @{2}"] {
        let refused = t.fails(&format!("ws {other}"));

        assert!(refused.contains("Commit or stash them first"), "{refused}");
        assert_eq!(t.read("main.txt"), "not committed\n");
        assert_eq!(t.status(), ["## topic", " M main.txt"]);
    }

    // On the same commit the changes come along, as without a branch in front.
    t.git("ws switch topic:projects/c");
    t.git("ws switch projects/b");
    assert_eq!(t.read("main.txt"), "not committed\n");
}

#[test]
fn rev_parse_gives_the_hash_of_the_view_that_a_switch_shows() {
    let t = Test::two_workspaces();
    let asked = t.git("ws rev-parse projects/c");

    assert_eq!(asked.len(), 40);
    assert_eq!(t.git("ws rev-parse main:projects/c"), asked);
    assert_eq!(t.git("ws rev-parse ."), t.oplog(VIEW)[0]);
    assert_eq!(t.git("ws rev-parse *"), "*");

    t.git(&format!("ws switch {}", &asked[..8]));
    assert_eq!(t.read("secret.txt"), "c\n");
    assert_eq!(t.oplog(VIEW)[0], asked);
    assert_eq!(t.git("ws rev-parse -"), t.oplog(VIEW)[1]);
    assert!(
        t.fails("ws rev-parse nope:projects/c")
            .contains("nope is not a branch")
    );
}

#[test]
fn op_log_entry_keeps_the_head_it_was_on() {
    let t = Test::workspace("b");

    t.git("ws status");
    t.git("checkout -q --detach");

    assert_eq!(t.oplog(HEAD), ["detached", "refs/heads/main"]);

    let lines = t.lines("ws op log");

    assert!(lines[0].contains("  detached  "), "{lines:?}");
    assert!(lines[1].contains("  main  "), "{lines:?}");
    assert!(lines[0].contains(" ago  checkout "), "{lines:?}");

    t.git("ws op restore -");
    assert_eq!(t.status(), ["## main...origin/main"]);
}

#[test]
fn op_restore_goes_back_to_the_branch_of_the_entry() {
    let t = Test::two_workspaces();

    // Two branches on one commit, and the workspace was on the second.
    t.git("checkout -q -b topic");
    t.git("ws switch projects/c");
    t.git("checkout -q main");
    assert_eq!(t.oplog(ACTION)[0], "checkout main");

    t.git("ws op restore @{2}");
    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.status(), ["## topic"]);

    // An entry without a branch goes back to no branch.
    t.git("checkout -q --detach");
    t.git("ws switch projects/c");
    t.git("checkout -q main");
    t.git("ws op restore @{2}");
    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(t.status(), ["## HEAD (no branch)"]);
}

#[test]
fn switch_takes_a_branch_to_show_the_view_on() {
    let t = Test::two_workspaces();

    t.git("checkout -q -b topic");
    t.write("main.txt", "topic\n");
    t.commit("on topic");
    t.git("checkout -q main");

    t.git("ws switch topic:projects/c");
    assert_eq!(t.read("secret.txt"), "c\n");
    assert_eq!(t.status(), ["## topic"]);

    // The checkout under the switch wrote no entry of its own.
    assert_eq!(
        t.oplog(ACTION)[..2],
        ["switch topic:/projects/c", "checkout main"]
    );

    // A dash only goes back to the view, and the branch stays.
    t.git("ws switch -");
    assert_eq!(t.read("main.txt"), "topic\n");
    assert_eq!(t.status(), ["## topic"]);

    t.git("ws switch main:.");
    assert_eq!(t.read("main.txt"), "b\n");
    assert_eq!(
        t.oplog(LOCATION)[..3],
        ["/projects/b", "/projects/b", "/projects/c"]
    );
    assert_eq!(t.oplog(ACTION)[0], "switch main:/projects/b");
}

#[test]
fn file_marked_to_be_added_comes_along_untracked() {
    let t = Test::two_workspaces();

    t.write("new.txt", "new\n");
    t.git("add -N new.txt");
    t.git("ws switch projects/c");

    assert!(!t.exists("new.txt"));

    t.git("ws switch projects/b");

    assert_eq!(t.read("new.txt"), "new\n");
    assert_eq!(t.status()[1..], ["?? new.txt"]);
}

#[test]
fn switch_takes_a_location_from_the_top_of_the_monorepo() {
    let t = Test::two_workspaces();

    t.git("ws switch /projects/c");
    assert_eq!(t.read("secret.txt"), "c\n");
    assert_eq!(t.oplog(ACTION)[0], "switch /projects/c");
}

#[test]
fn flush_makes_the_branch_ready_to_be_pushed_without_pushing() {
    let t = Test::workspace("b");

    t.write("main.txt", "b2\n");
    t.commit("change");

    let made = t.head();

    assert!(t.says("ws flush").contains("main is ready to be pushed"));

    // The branch sits on the commit of the monorepo now, and the files are as they were.
    let flushed = t.head();

    assert_ne!(flushed, made);
    assert_eq!(t.read("main.txt"), "b2\n");
    assert_eq!(t.status(), ["## main...origin/main [ahead 1]"]);
    assert!(t.says("ws flush").contains("ready to be pushed already"));

    t.git("push -q");
    assert_eq!(t.tip("main"), flushed);
    assert_eq!(t.changed(), ["projects/b/main.txt"]);
    t.assert_settled();
}

#[test]
fn commit_can_be_amended_after_a_flush() {
    let t = Test::workspace("b");

    t.write("main.txt", "b2\n");
    t.commit("change");
    t.git("ws flush");

    t.write("main.txt", "b3\n");
    t.git("add -A");
    t.git("commit -q --amend --no-edit");
    t.git("push -q");
    assert_eq!(t.pushed("projects/b/main.txt"), "b3");
    assert_eq!(t.pushed_subjects(2), ["change", "init"]);
}

#[test]
fn flush_takes_another_branch_or_all_of_them() {
    let t = Test::workspace("b");

    t.git("checkout -q -b one");
    t.write("main.txt", "one\n");
    t.commit("one");
    t.git("checkout -q -b two");
    t.write("main.txt", "two\n");
    t.commit("two");
    t.git("checkout -q main");

    let one = t.git("rev-parse one");
    let two = t.git("rev-parse two");

    t.git("ws flush -b one");
    assert_ne!(t.git("rev-parse one"), one);
    assert_eq!(t.git("rev-parse two"), two);

    t.git("ws flush --all");
    assert_ne!(t.git("rev-parse two"), two);
    assert_eq!(t.git("rev-parse two~1"), t.git("rev-parse one"));

    t.git("push -q origin two");
    assert_eq!(t.tip("two"), t.git("rev-parse two"));
    assert!(
        t.fails("ws flush -b nope")
            .contains("there is no branch nope")
    );
}

/// A workspace of the monorepo's root, which leaves the folders of the projects out.
fn root_workspace() -> Test {
    let t = Test::new();

    t.upstream_files(&[
        (".workspace.toml", "sparse-exclude = [\"projects/*\"]\n"),
        ("projects/.gitkeep", ""),
    ]);
    t.clone("/");

    t
}

#[test]
fn root_is_a_workspace_without_the_folders_it_leaves_out() {
    let t = root_workspace();

    assert_eq!(t.read("README.md"), "root\n");
    assert!(t.exists("projects/.gitkeep"));
    assert!(!t.exists("projects/b"));

    t.write("README.md", "root2\n");
    t.commit("root");
    t.git("push -q");
    assert_eq!(t.changed(), ["README.md"]);
    assert_eq!(t.pushed("projects/b/main.txt"), "b");

    t.git("ws switch projects/b");
    assert_eq!(t.read("main.txt"), "b\n");

    t.git("ws switch /");
    assert_eq!(t.read("README.md"), "root2\n");
    assert!(!t.exists("projects/b"));
    assert_eq!(t.oplog(LOCATION)[..3], ["/", "/projects/b", "/"]);

    t.git("ws switch *");
    assert_eq!(t.read("projects/b/main.txt"), "b\n");
}

#[test]
fn commit_that_looks_the_same_in_the_workspace_gets_no_stand_in() {
    let t = Test::new();

    // The folder that the root leaves out comes later. The commits before it look the same in the
    // workspace as in the monorepo.
    t.upstream(".workspace.toml", "sparse-exclude = [\"later/*\"]\n");
    t.src("push -q origin main:old");
    t.upstream("later/x/file.txt", "x\n");
    t.clone("/");
    assert!(!t.exists("later/x"));

    // Git fails on a ref that replaces a commit with itself.
    assert_eq!(t.subjects(3), ["upstream", "upstream", "init"]);
    assert_eq!(t.lines("for-each-ref refs/replace").len(), 1);

    t.git("ws switch projects/b");
    t.git("ws switch /");
    assert_eq!(t.subjects(3), ["upstream", "upstream", "init"]);

    t.git("checkout -q old");
    t.write("README.md", "root2\n");
    t.commit("on the old branch");
    t.git("push -q");
    assert_eq!(
        t.mono("log -2 --format=%s old"),
        "on the old branch\nupstream"
    );

    // The first commit has no .workspace.toml to tell it by.
    t.git("checkout -q -b first main~2");
    assert_eq!(t.subjects(1), ["init"]);
}

#[test]
fn branch_on_a_commit_from_other_history_is_taken_back() {
    let t = root_workspace();

    // The commit has none of the folders that the root leaves out, as a commit of the monorepo
    // that needs no stand-in.
    let tree = t.git("rev-parse HEAD:projects");
    let foreign = t.git(&format!("commit-tree {tree} -m foreign"));
    let refused = t.fails(&format!("checkout -b foreign {foreign}"));

    assert!(refused.contains("/ does not exist on the branch foreign"));
}

#[test]
fn branch_on_a_commit_that_is_not_pushed_and_needs_no_stand_in_is_shown() {
    let t = Test::new();

    // The first commit has no .workspace.toml, and none of the folders that the root leaves out.
    t.upstream(".workspace.toml", "sparse-exclude = [\"later/*\"]\n");
    t.clone("/");
    t.git("ws stop");
    t.git("checkout -q -b old main~1");
    t.write("README.md", "old2\n");
    t.commit("on old");
    t.git("checkout -q main");
    t.git("ws switch /");
    assert!(t.lines("for-each-ref refs/replace").is_empty());

    t.git("checkout -q old");
    assert_eq!(t.read("README.md"), "old2\n");
    assert_eq!(t.subjects(2), ["on old", "init"]);
}

#[test]
fn folder_that_is_left_out_can_still_be_mapped() {
    let t = root_workspace();

    t.write(".git/info/exclude", ".workspace.local.toml\n");
    t.write(
        ".workspace.local.toml",
        "[mappings]\n\"projects/b\" = \"/projects/b\"\n",
    );
    t.git("ws switch .");
    assert!(!t.exists("projects/a"));

    t.write("projects/b/main.txt", "b2\n");
    t.commit("through the mapping");
    t.git("push -q");
    assert_eq!(t.changed(), ["projects/b/main.txt"]);
    assert_eq!(t.pushed("projects/a/lib.txt"), "a");
}

#[test]
fn commit_into_a_folder_that_is_left_out_cannot_be_pushed() {
    let t = root_workspace();

    t.write("projects/new/file.txt", "new\n");
    t.commit("new");

    assert!(t.fails("push").contains("projects/new is left out"));
}

#[test]
fn edit_adds_a_local_mapping_that_the_next_switch_shows() {
    let t = root_workspace();

    t.write(".git/info/exclude", ".workspace.local.toml\n");
    t.git("-C projects ws edit --local add ./b");
    assert!(!t.exists("projects/b"));

    t.git("ws edit add --local /projects/a libs/a");
    assert!(
        t.fails("ws edit --local add /projects/c libs/a")
            .contains("libs/a is mapped already")
    );

    t.git("ws edit --local add projects/c");
    t.git("ws switch .");
    assert_eq!(t.read("projects/b/main.txt"), "b\n");
    assert_eq!(t.read("libs/a/lib.txt"), "a\n");
    assert_eq!(t.read("c/secret.txt"), "c\n");

    t.git("-C libs ws edit remove a");
    assert_eq!(t.read("libs/a/lib.txt"), "a\n");

    t.git("ws switch .");
    assert!(!t.exists("libs/a"));
    assert_eq!(t.read("projects/b/main.txt"), "b\n");
    assert!(
        t.fails("ws edit remove libs/a")
            .contains("nothing is mapped at libs/a")
    );
    assert!(
        t.fails("ws edit --shared remove projects/b")
            .contains("nothing is mapped at projects/b in .workspace.toml")
    );
    assert_eq!(t.status(), ["## main...origin/main"]);
}

#[test]
fn edit_that_a_new_layout_would_refuse_leaves_the_file_as_it_was() {
    let t = root_workspace();

    assert!(
        t.fails("ws edit add --local projects/nope")
            .contains("nope")
    );
    assert!(!t.exists(".workspace.local.toml"));

    let before = t.read(".workspace.toml");

    assert!(t.fails("ws edit add projects/nope").contains("nope"));
    assert_eq!(t.read(".workspace.toml"), before);

    t.git("ws edit add projects/b");
    assert!(t.fails("ws edit add --local projects/a b").contains("'b'"));
    assert!(!t.exists(".workspace.local.toml"));
}

#[test]
fn edit_for_everyone_is_committed_with_the_workspace_toml() {
    let t = root_workspace();

    t.git("ws edit add projects/b");
    t.git("ws switch .");
    assert_eq!(t.read("b/main.txt"), "b\n");

    t.commit("edit");
    t.git("push -q");
    assert_eq!(t.changed(), [".workspace.toml"]);
    assert!(t.pushed(".workspace.toml").contains("b = \"/projects/b\""));
}

#[test]
fn edit_leaves_a_generated_workspace_toml_alone() {
    let t = Test::new();

    t.upstream(
        ".workspace.toml",
        "generated = \"some tool\"\nsparse-exclude = [\"projects/*\"]\n",
    );
    t.clone("/");

    assert!(
        t.fails("ws edit --shared add projects/b")
            .contains("some tool")
    );

    assert!(
        t.fails("ws edit remove nope")
            .contains("nothing is mapped at nope")
    );

    t.git("ws edit add projects/b");
    assert!(t.read(".workspace.local.toml").contains("projects/b"));
    t.git("ws switch .");
    assert_eq!(t.read("b/main.txt"), "b\n");
}

#[test]
fn edit_keeps_the_comments_and_the_spacing_of_the_file() {
    let t = root_workspace();
    let before = "# the root\nsparse-exclude = [\"projects/*\"] # every project\n\n[mappings]\n\"libs/a\" = \"/projects/a\"   # first\n";

    t.write(".workspace.toml", before);
    t.git("ws edit add projects/b");
    assert_eq!(
        t.read(".workspace.toml"),
        format!("{before}b = \"/projects/b\"\n")
    );

    t.git("ws edit remove b");
    assert_eq!(t.read(".workspace.toml"), before);
}

#[test]
fn edit_leaves_a_folder_out_and_shows_it_again() {
    let t = root_workspace();
    let before = "sparse-exclude = [\n    \"projects/*\", # every project\n]\n";

    t.write(".workspace.toml", before);
    t.write(".git/info/exclude", ".workspace.local.toml\n");
    t.write("tools/x.txt", "x\n");
    t.commit("tools");
    t.git("-C tools ws edit sparse-exclude .");
    assert_eq!(
        t.read(".workspace.toml"),
        "sparse-exclude = [\n    \"projects/*\", # every project\n    \"tools\",\n]\n"
    );

    t.git("ws switch .");
    assert!(!t.exists("tools"));

    t.git("ws edit sparse-exclude --remove tools");
    assert_eq!(t.read(".workspace.toml"), before);
    assert!(
        t.fails("ws edit sparse-exclude --remove tools")
            .contains("tools is not in `sparse-exclude`")
    );

    t.git("ws edit sparse-exclude --local tools");
    assert_eq!(
        t.read(".workspace.local.toml"),
        "sparse-exclude = [\"tools\"]\n"
    );

    t.git("ws edit sparse-exclude --remove tools");
    assert_eq!(t.read(".workspace.local.toml"), "sparse-exclude = []\n");

    t.git("ws switch .");
    assert_eq!(t.read("tools/x.txt"), "x\n");
}

#[test]
fn trace_prints_the_time_of_every_step_and_git_command() {
    let mut t = Test::workspace("b");

    t.env.push(("GIT_WS_TRACE", "1".to_string()));

    let said = t.says("ws switch *");

    assert!(said.contains("s]   0."), "{said}");
    assert!(said.contains("s  git "), "{said}");
    assert!(said.contains("s] done"), "{said}");
}

#[test]
fn folder_with_only_a_local_file_is_a_workspace_of_this_checkout() {
    let t = Test::workspace("b");

    t.git("ws switch *");
    t.write(".git/info/exclude", ".workspace.local.toml\n");
    assert!(
        t.fails("ws switch projects/c")
            .contains("no .workspace.toml at '/projects/c', and no .workspace.local.toml")
    );

    t.write(
        "projects/c/.workspace.local.toml",
        "[mappings]\n\".modules/a\" = \"/projects/a\"\n",
    );
    t.git("ws switch projects/c");
    assert_eq!(t.read("secret.txt"), "c\n");
    assert_eq!(t.read(".modules/a/lib.txt"), "a\n");
    assert!(t.git("ws status").contains("from /projects/a  local"));

    t.write("secret.txt", "c2\n");
    t.commit("in a workspace of my own");
    t.git("push -q");
    assert_eq!(t.changed(), ["projects/c/secret.txt"]);

    t.git("checkout -q -b topic");
    t.write("secret.txt", "c3\n");
    t.commit("on a branch");
    t.git("checkout -q main");
    t.git("checkout -q topic");
    assert_eq!(t.read("secret.txt"), "c3\n");

    t.git("pull -q origin main");
    t.git("ws edit add /projects/b b");
    assert!(!t.exists(".workspace.toml"));
    t.git("ws edit remove b");
    t.git("ws edit --local remove .modules/a");
    t.git("ws switch .");
    assert!(!t.exists(".modules"));

    t.git("ws switch *");
    assert_eq!(t.read("projects/c/secret.txt"), "c3\n");
    assert!(t.exists("projects/c/.workspace.local.toml"));
}

#[test]
fn failed_switch_to_a_folder_with_only_a_local_file_leaves_the_clone_as_it_was() {
    let t = Test::workspace("b");

    t.git("ws switch *");
    t.write("projects/c/.workspace.local.toml", "[mappings]\n");
    t.git("rm -q -r projects/c");

    assert!(
        t.fails("ws switch projects/c")
            .contains("putting everything back")
    );
    assert_eq!(t.git("config ws.local"), "false");
}

/// A workspace of projects/b that was cloned from a URL, so it only has the files it shows. A
/// checkout of anything else has to download files, and asks first.
fn without_other_files() -> Test {
    let mut t = Test::new();

    t.mono("config uploadpack.allowFilter true");
    t.over_transport();
    t.clone("projects/b");

    t
}

#[test]
fn no_to_the_question_of_a_switch_leaves_the_workspace_as_it_was() {
    let t = without_other_files();

    let Some(asked) = t.at_terminal("ws switch '*'", "n\n") else {
        return;
    };

    assert!(asked.contains("Go on? [y/N]"), "{asked}");
    assert!(asked.contains("the workspace is as it was"), "{asked}");
    assert!(t.git("ws status").contains(" /projects/b  "));
    assert_eq!(t.read("main.txt"), "b\n");

    t.write(".git/info/exclude", ".workspace.local.toml\n");

    let asked = t
        .at_terminal("ws edit --local --switch add /projects/c", "n\n")
        .unwrap();

    assert!(asked.contains("the edit is kept in its file"), "{asked}");
    assert!(!t.exists("c"));
    t.assert_settled();
}

#[test]
fn edit_with_switch_lays_the_workspace_out_right_away() {
    let t = root_workspace();

    t.write(".git/info/exclude", ".workspace.local.toml\n");
    t.git("-C projects ws edit --local add ./b --switch");
    assert_eq!(t.read("projects/b/main.txt"), "b\n");

    t.git("ws edit --switch remove projects/b");
    assert!(!t.exists("projects/b"));
}

#[test]
fn switch_says_how_many_files_it_has_to_download() {
    let not_here = "not here yet";

    // A clone of a path has every file of the monorepo already.
    assert!(!Test::workspace("b").says("ws switch *").contains(not_here));

    let t = without_other_files();

    assert!(t.says("ws switch * --yes").contains(not_here));
    assert!(!t.says("ws switch projects/b").contains(not_here));
}
