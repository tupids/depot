//! `git ws enable` and `disable`: the hooks and settings that make a clone a workspace.

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use anyhow::{Context, Result, bail};
use gix::ObjectId;

use crate::cancel;
use crate::carry::PARKED;
use crate::commands::switch::switch_to;
use crate::fetch::{self, placeholder};
use crate::push::CARRIED;
use crate::repo::{
    self, FETCH, LAYOUT, MONO, REMOTE, Repo, VIEW_LOCAL, VIEW_PATH, YES, capture, common_dir,
    delete_ref, list, quote, set_ref, step, text, top_dir, workspace_dir,
};
use crate::worktrees;

/// Runs a git command that changes the clone, or only lists it.
fn change(repo: &Repo, args: &[&str]) -> Result<()> {
    let words: Vec<String> = args.iter().map(|word| quote(word)).collect();

    if repo.plan(&format!("git {}", words.join(" "))) {
        return Ok(());
    }

    repo.output(args, None)?;

    Ok(())
}

fn write_hook(path: &Path, script: &str) -> Result<()> {
    std::fs::write(path, script)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;

    Ok(())
}

/// Makes the remote `was` the hidden remote REMOTE. Git puts the branches of a remote under
/// refs/remotes/, where `git branch -r` would list them in the monorepo's layout.
pub fn adopt(repo: &Repo, was: &str) -> Result<()> {
    let listed = format!("refs/remotes/{was}/");
    let specs = repo.config_all(&format!("remote.{was}.fetch"));

    if was != REMOTE && repo.config(&format!("remote.{was}.url")).is_some() {
        let old = format!("remote.{was}");
        let renamed = format!("remote.{REMOTE}");

        change(repo, &["config", "--rename-section", &old, &renamed])?;
    }

    let hidden: Vec<String> = specs
        .iter()
        .map(|spec| spec.replace(&listed, MONO))
        .collect();

    // A fetch also updates the refs that this setting names, so it has to name the new place.
    if hidden != specs {
        change(repo, &["config", "--unset-all", FETCH])?;

        for spec in &hidden {
            change(repo, &["config", "--add", FETCH, spec])?;
        }
    }

    if repo.plan(&format!("# every {listed}<branch> becomes {MONO}<branch>")) {
        return Ok(());
    }

    let mut edits = vec![delete_ref(&format!("{listed}HEAD"))?];

    for (name, id) in repo.refs(&listed)? {
        edits.push(set_ref(&name.replacen(&listed, MONO, 1), id, None)?);
        edits.push(delete_ref(&name)?);
    }

    repo.update_refs(edits)
}

/// The hooks of a workspace that git runs in the clone itself.
const CLIENT_HOOKS: [&str; 4] = [
    "reference-transaction",
    "post-checkout",
    "pre-rebase",
    "post-rewrite",
];

/// Hooks that earlier versions of this program wrote. The reference-transaction hook does their
/// work now.
const OLDER_HOOKS: [&str; 3] = ["post-commit", "post-merge", "prepare-commit-msg"];

/// The hooks in the git directory `dir` that an earlier version of this program wrote. A hook of
/// the same name that the user wrote is not among them.
fn older_hooks(dir: &str) -> Vec<PathBuf> {
    OLDER_HOOKS
        .iter()
        .map(|name| Path::new(dir).join("hooks").join(name))
        .filter(|file| std::fs::read_to_string(file).is_ok_and(|had| had.contains(" git-hook ")))
        .collect()
}

/// What `run` would change in the clone, as git commands. Nothing is changed.
fn plan(repo: &mut Repo, run: impl Fn(&mut Repo) -> Result<()>) -> Result<Vec<String>> {
    repo.plans = true;

    let done = run(repo);

    repo.plans = false;
    done?;

    Ok(repo.planned.take())
}

/// Lists the commands that `enable` or `disable` is about to run, and asks before it goes on.
/// Both rename remotes and change hooks, which other tools that use the clone may depend on, so
/// a script has to pass `--yes`.
fn confirm(header: &str, commands: &[String]) -> Result<()> {
    eprintln!("{header}");

    for command in commands {
        list(command);
    }

    repo::confirm(true)
}

/// Makes a workspace of the plain clone that the command was run in. It shows the whole monorepo
/// until `git ws switch`. A clone that is a workspace already gets its hooks and settings
/// again, which hold the paths of the workspace and of this program.
pub fn enable() -> Result<()> {
    let dir = common_dir()?;
    let mut repo = Repo::new(&dir)?;

    if repo.config("ws.replace").is_some() {
        let again = |repo: &mut Repo| -> Result<()> {
            if repo.config("remote.origin.url").as_deref() != Some(&dir) {
                repo.set_config(&[("remote.origin.url", &dir)])?;
            }

            install(repo)
        };

        let commands = plan(&mut repo, again)?;

        if commands.is_empty() {
            println!("git ws is already enabled for this clone");

            return Ok(());
        }

        confirm(
            "git ws is already enabled for this clone. The following commands are going to be run to enable it again:",
            &commands,
        )?;
        again(&mut repo)?;
        println!("git ws is enabled for this clone again");

        return Ok(());
    }

    top_dir()?;

    // The stand-ins of a clone with more than one worktree are refs of each worktree, which
    // `adopt` in worktrees.rs only sets up for a workspace.
    if worktrees::linked(&repo)? {
        bail!(
            "this clone has more than one worktree. Remove the others with `git worktree remove`, enable workspaces, then add them again"
        );
    }

    if repo.config("remote.origin.url").is_none() {
        bail!("this clone has no remote called origin");
    }

    if repo.config(&format!("remote.{REMOTE}.url")).is_some() {
        bail!("this clone already has a remote called {REMOTE}");
    }

    // A push in a workspace goes to the URL that the workspace fetches from.
    if repo.config("remote.origin.pushurl").is_some() {
        bail!("origin has a push URL, which a workspace cannot use");
    }

    if repo.config("core.hooksPath").is_some() {
        bail!("core.hooksPath is set, so git would not run the hooks of a workspace");
    }

    // A switch removes every stand-in, and it could not tell these apart from them.
    if !repo.refs("refs/replace/")?.is_empty() {
        bail!("this clone has `git replace` refs, which a workspace needs for itself");
    }

    for name in CLIENT_HOOKS {
        if Path::new(&dir).join("hooks").join(name).exists() {
            bail!("this clone has a {name} hook, which a workspace needs for itself");
        }
    }

    // The default branch of the monorepo, as `git clone` noted it.
    let default = repo.output(&["symbolic-ref", "refs/remotes/origin/HEAD"], None);
    let branch = match default {
        Ok(name) => text(name)?.replacen("refs/remotes/origin/", "", 1),
        Err(_) => repo
            .git
            .head_name()?
            .context("check out a branch first")?
            .shorten()
            .to_string(),
    };

    let make = |repo: &mut Repo| -> Result<()> {
        adopt(repo, "origin")?;
        repo.set_config(&[
            ("ws.path", ""),
            ("ws.branch", &branch),
            ("ws.replace", "true"),
            ("remote.origin.url", &dir),
            ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
        ])?;

        install(repo)?;

        if repo.plan("# origin gets the branches of the monorepo") {
            return Ok(());
        }

        fetch::offer(repo, &[])?;

        fetch::copy_offer(repo)
    };

    let commands = plan(&mut repo, make)?;

    confirm(
        "The following commands are going to be run to enable workspaces:",
        &commands,
    )?;

    // The steps are short and need no network. A cancel waits for them.
    cancel::ignore()?;

    if let Err(error) = make(&mut repo) {
        step("that failed, putting the clone back");

        if let Err(failure) = unmake(&dir, false) {
            bail!("{error:#}\nputting the clone back failed too: {failure:#}");
        }

        return Err(error);
    }

    println!("git ws is enabled for this clone. Run `git ws switch <path>`");

    Ok(())
}

/// Makes a plain clone of the workspace that the command was run in.
pub fn disable() -> Result<()> {
    workspace_dir()?;

    let dir = common_dir()?;

    // shortcut: only a clone with one worktree is turned back. Upgrade by stopping the view of
    // every worktree first.
    if worktrees::linked(&Repo::new(&dir)?)? {
        bail!(
            "this clone has more than one worktree. Remove the others with `git worktree remove` first"
        );
    }

    let shown = Repo::new(&dir)?.workspace_path().is_some();
    let mut commands = unmake(&dir, true)?;

    if shown {
        commands.insert(0, "git ws stop".to_string());
    }

    confirm(
        "The following commands are going to be run to disable workspaces:",
        &commands,
    )?;

    // The switch has its own question, which this one has answered.
    YES.store(true, Ordering::Relaxed);

    if shown {
        switch_to(None, None)?;
    }

    // Only the workspace knows where these files belong.
    if Path::new(&dir).join(PARKED).exists() {
        bail!("untracked files are still in .git/{PARKED}. Move them out, then run this again");
    }

    cancel::ignore()?;
    unmake(&dir, false)?;
    println!("git ws is disabled for this clone");

    Ok(())
}

fn unset(repo: &Repo, key: &str, value: &str) -> Result<()> {
    let mut command = repo.command();

    command.args(["config", "--fixed-value", "--unset-all", key, value]);

    if repo.plan(&format!(
        "git config --fixed-value --unset-all {key} {}",
        quote(value)
    )) {
        return Ok(());
    }

    // Git exits with 5 when the setting is not in the file.
    match capture(command, None)?.status.code() {
        Some(0 | 5) => Ok(()),
        _ => bail!("cannot remove the setting {key} in {}", repo.dir),
    }
}

fn remove_file(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("cannot remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Removes the hooks and files of a workspace from the git directory `dir`.
fn remove_files(dir: &str) -> Result<()> {
    for name in CLIENT_HOOKS {
        remove_file(&Path::new(dir).join("hooks").join(name))?;
    }

    for file in older_hooks(dir) {
        remove_file(&file)?;
    }

    for name in ["pre-receive", "post-receive"] {
        remove_file(&Path::new(dir).join("ws-hooks").join(name))?;
    }

    std::fs::remove_dir(Path::new(dir).join("ws-hooks")).ok();

    for name in [LAYOUT, VIEW_PATH, VIEW_LOCAL, "ws-settle", "ws-map"] {
        remove_file(&Path::new(dir).join(name))?;
    }

    Ok(())
}

/// Takes away what `enable` and `install` gave the clone in `dir`, which has to show the
/// whole monorepo. It also puts a clone back that `enable` only changed in part, so every
/// step leaves alone what is not there. With `plans` the changes are only listed, and returned.
fn unmake(dir: &str, plans: bool) -> Result<Vec<String>> {
    let mut repo = Repo::new(dir)?;

    repo.plans = plans;

    let listed = "refs/remotes/origin/";
    let default = repo.config("ws.branch");

    if !repo.plan("# the hooks and files of the workspace in .git are removed") {
        remove_files(dir)?;
    }

    let mono: HashMap<String, ObjectId> = repo
        .refs(MONO)?
        .into_iter()
        .map(|(name, id)| (name.replacen(MONO, listed, 1), id))
        .collect();
    let mut edits = Vec::new();

    for prefix in ["refs/namespaces/ws/", "refs/replace/", "refs/ws/", CARRIED] {
        for (name, _) in repo.refs(prefix)? {
            edits.push(delete_ref(&name)?);
        }
    }

    // A workspace lists a branch that is not fetched as a placeholder. A plain clone does not list
    // it at all.
    for (name, id) in repo.refs(listed)? {
        let branch = name.replacen(listed, "", 1);

        if !mono.contains_key(&name) && id == placeholder(&repo, &branch)? {
            edits.push(delete_ref(&name)?);
        }
    }

    for (name, id) in &mono {
        edits.push(set_ref(name, *id, None)?);
    }

    if !repo.plan(&format!(
        "# every {MONO}<branch> becomes {listed}<branch>, and the other refs of the workspace are removed"
    )) {
        repo.update_packed_refs(edits)?;
    }

    let section = format!("remote.{REMOTE}");
    let specs = repo.config_all(FETCH);

    if repo.config(&format!("{section}.url")).is_some() {
        if repo.config("remote.origin.url").is_some() {
            change(&repo, &["config", "--remove-section", "remote.origin"])?;
        }

        change(
            &repo,
            &["config", "--rename-section", &section, "remote.origin"],
        )?;

        unset(&repo, "remote.origin.pushurl", "push-to-origin-instead")?;

        if !specs.is_empty() {
            change(&repo, &["config", "--unset-all", "remote.origin.fetch"])?;
        }

        for spec in specs {
            let shown = spec.replace(MONO, listed);

            change(&repo, &["config", "--add", "remote.origin.fetch", &shown])?;
        }
    }

    if repo.config("ws.replace").is_some() {
        change(&repo, &["config", "--remove-section", "ws"])?;
    }

    for (key, value) in [
        ("log.excludeDecoration", "refs/replace/"),
        ("log.excludeDecoration", "refs/namespaces/"),
        ("log.excludeDecoration", "refs/ws/"),
        ("notes.rewriteRef", CARRIED),
        ("checkout.defaultRemote", "origin"),
    ] {
        unset(&repo, key, value)?;
    }

    // `git clone` notes the default branch of the remote this way.
    if let Some(branch) = default {
        let target = format!("{listed}{branch}");

        if mono.contains_key(&target) {
            let head = format!("{listed}HEAD");

            change(&repo, &["symbolic-ref", &head, &target])?;
        }
    }

    Ok(repo.planned.take())
}

/// The path that the hooks and settings of a workspace start this program by.
fn program() -> Result<PathBuf> {
    let exe = std::fs::canonicalize(std::env::current_exe()?)?;
    let path = std::env::var_os("PATH").unwrap_or_default();

    // A link on the PATH, such as the one of a nix profile, is stored as it is. An upgrade moves
    // the program and points the link at the new one.
    let link = std::env::split_paths(&path)
        .map(|folder| folder.join("git-ws"))
        .filter(|link| link.is_absolute())
        .find(|link| std::fs::canonicalize(link).is_ok_and(|target| target == exe));

    Ok(link.unwrap_or(exe))
}

/// The script of a hook that git runs in the clone. `filter` decides in the shell whether the hook
/// has anything to do, and `run` starts this program, which is at `exe`. Only exit code 1 of the
/// program, a refusal, stops git. Without the program, or after a crash or a kill, git goes on and
/// the next `git ws` command catches up.
fn client_hook(exe: &str, filter: &str, run: &str) -> String {
    format!(
        "#!/bin/sh\n{filter}if [ ! -x {exe} ]; then\n    printf 'git ws: %s is not there, so git goes on without the workspace. Install git ws again and run any `git ws` command here, which points the hooks at it\\n' {exe} >&2\n    exit 0\nfi\n{run}\nstatus=$?\n[ $status -le 1 ] && exit $status\nprintf 'git ws: git ws stopped with exit code %s, so git goes on without it. The next `git ws` command catches up\\n' $status >&2\nexit 0\n"
    )
}

/// The hooks of a workspace, each as its file and its script. They start this program, which is
/// at `exe`.
fn hook_scripts(repo: &Repo, exe: &str) -> Vec<(PathBuf, String)> {
    let me = format!("{exe} git-hook");
    // From a linked worktree the common dir is worktrees/<name>/../.., which stops resolving once
    // that worktree is removed, and the hooks keep the path.
    let common = std::fs::canonicalize(&repo.common).unwrap_or_else(|_| repo.common.clone().into());
    let common = common.to_string_lossy();
    let hooks = Path::new(&*common).join("ws-hooks");
    let client_hooks = Path::new(&*common).join("hooks");
    let marker = quote(&format!("{common}/ws-settle"));
    let dir = quote(&common);
    let mut scripts = Vec::new();

    for name in ["pre-receive", "post-receive"] {
        scripts.push((
            hooks.join(name),
            format!("#!/bin/sh\nexec {me} {name} {dir}\n"),
        ));
    }

    // Git runs reference-transaction for every ref update, so the shell part decides cheaply. This
    // program only starts when HEAD or a branch moves, and when a push is waiting to be settled.
    // Its `prepared` phase can refuse the move, and its `committed` phase follows it up.
    let transaction_filter = format!(
        "case \"$1\" in\nprepared | committed) ;;\n*) exit 0 ;;\nesac\nmoves=$(cat)\nif [ \"$1\" = prepared ] || [ ! -f {marker} ]; then\n    case \"$moves\" in\n    *\" HEAD\"* | *\" refs/heads/\"*) ;;\n    *) exit 0 ;;\n    esac\nfi\n"
    );

    scripts.push((
        client_hooks.join("reference-transaction"),
        client_hook(
            exe,
            &transaction_filter,
            &format!("printf '%s\\n' \"$moves\" | {me} transaction \"$1\" {dir}"),
        ),
    ));

    // Git passes 1 as the third word for a checkout of a branch, and 0 for one of files.
    scripts.push((
        client_hooks.join("post-checkout"),
        client_hook(
            exe,
            "[ \"$3\" = 1 ] || exit 0\n",
            &format!("{me} post-checkout {dir} \"$2\""),
        ),
    ));

    // Git only gives the second word when the rebase names a branch. The refusals are in
    // checkout.rs.
    scripts.push((
        client_hooks.join("pre-rebase"),
        client_hook(
            exe,
            "",
            &format!("{me} pre-rebase {dir} \"$1\" ${{2:+\"$2\"}}"),
        ),
    ));

    // Git passes amend or rebase as the first word.
    scripts.push((
        client_hooks.join("post-rewrite"),
        client_hook(
            exe,
            "[ \"$1\" = rebase ] || exit 0\n",
            &format!("{me} rebased {dir}"),
        ),
    ));

    scripts
}

/// Runs in place of a hook that an earlier version of this program wrote, with the words it
/// passed. The hooks of this version are written over it, and the work of this one run of the hook
/// is left undone.
pub fn reinstall(args: &[String]) -> Result<()> {
    let dir = args
        .get(1)
        .context("a hook of an earlier version ran without the git directory")?;

    install(&mut Repo::from_client_hook(dir)?)?;
    step("the hooks of the workspace were written again for this version of git ws");

    Ok(())
}

pub fn install(repo: &mut Repo) -> Result<()> {
    let exe = program()?;
    let path = exe
        .to_str()
        .context("the path of this program is not UTF-8")?;
    let exe = quote(path);
    let me = format!("{exe} git-hook");
    let scripts = hook_scripts(repo, &exe);
    let written = |(file, script): &(PathBuf, String)| {
        std::fs::read_to_string(file).is_ok_and(|had| had == *script)
    };

    let older = older_hooks(&repo.common);

    if !(scripts.iter().all(written) && older.is_empty())
        && !repo.plan("# the hooks of the workspace are written to .git/hooks and .git/ws-hooks")
    {
        for file in &older {
            remove_file(file)?;
        }

        // `enable` refuses a clone that has one of these hooks, but only knows the hooks of its
        // own version. A later version writes more hooks, and one that the user added in between
        // is not written over.
        for (file, _) in &scripts {
            if std::fs::read_to_string(file).is_ok_and(|had| !had.contains(" git-hook ")) {
                bail!(
                    "this clone has its own hook {}, which a workspace needs for itself",
                    file.display()
                );
            }
        }

        for (file, script) in &scripts {
            std::fs::create_dir_all(file.parent().context("a hook is in a folder")?)?;
            write_hook(file, script)?;
        }
    }

    let upload = format!("{me} upload-pack");
    let receive = format!("{me} receive-pack");
    let push_url = format!("remote.{REMOTE}.pushurl");
    let settings = [
        // Without this, `git log --decorate` reads every stand-in before it prints anything,
        // and labels every commit "replaced". Hiding those refs makes git show all the others,
        // so the refs that origin serves from are hidden as well.
        ("log.excludeDecoration", "refs/replace/"),
        ("log.excludeDecoration", "refs/namespaces/"),
        ("log.excludeDecoration", "refs/ws/"),
        // Git then copies the note of a commit to what an amend or a rebase makes of it.
        // `git ws switch` writes those notes.
        ("notes.rewriteRef", CARRIED),
        // `git checkout <branch>` looks the branch up through the fetch setting of every
        // remote, so it finds it under both and has to be told which one to use.
        ("checkout.defaultRemote", "origin"),
        ("remote.origin.uploadpack", upload.as_str()),
        ("remote.origin.receivepack", receive.as_str()),
        // Pushing a branch of the workspace straight to the monorepo would put workspace-layout
        // commits into it.
        (push_url.as_str(), "push-to-origin-instead"),
    ];

    // A clone that is a workspace already only lists the settings that it lacks. Every value of
    // such a setting is listed, because they are written together.
    let lacks = |key: &str| {
        settings.iter().any(|(other, value)| {
            *other == key && !repo.config_all(key).iter().any(|had| had == value)
        })
    };
    let listed: Vec<(&str, &str)> = if repo.plans && repo.config("ws.replace").is_some() {
        settings
            .iter()
            .copied()
            .filter(|(key, _)| lacks(key))
            .collect()
    } else {
        settings.to_vec()
    };

    repo.set_config(&listed)
}
