//! `git view install`, `enable` and `disable`: the hooks and settings that make a clone a view.

use std::collections::HashMap;
use std::io::IsTerminal;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use gix::ObjectId;

use crate::cancel;
use crate::carry::PARKED;
use crate::commands::switch::switch;
use crate::fetch::{self, placeholder};
use crate::push::CARRIED;
use crate::repo::{
    FETCH, LAYOUT, MONO, REMOTE, Repo, capture, delete_ref, git_dir, set_ref, step, text, top_dir,
    view_dir,
};

/// `word` quoted for a shell command.
fn quote(word: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"@%+=:,./-_".contains(&byte);

    if !word.is_empty() && word.bytes().all(plain) {
        return word.to_string();
    }

    format!("'{}'", word.replace('\'', "'\"'\"'"))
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

        repo.output(&["config", "--rename-section", &old, &renamed], None)?;
    }

    let hidden: Vec<String> = specs
        .iter()
        .map(|spec| spec.replace(&listed, MONO))
        .collect();

    // A fetch also updates the refs that this setting names, so it has to name the new place.
    if hidden != specs {
        repo.output(&["config", "--unset-all", FETCH], None)?;

        for spec in &hidden {
            repo.output(&["config", "--add", FETCH, spec], None)?;
        }
    }

    let mut edits = vec![delete_ref(&format!("{listed}HEAD"))?];

    for (name, id) in repo.refs(&listed)? {
        edits.push(set_ref(&name.replacen(&listed, MONO, 1), id, None)?);
        edits.push(delete_ref(&name)?);
    }

    repo.update_refs(edits)
}

/// The hooks of a view that git runs in the clone itself.
const CLIENT_HOOKS: [&str; 4] = [
    "reference-transaction",
    "post-checkout",
    "post-merge",
    "post-rewrite",
];

/// Asks before `enable` and `disable` change the clone. Both rename remotes and change hooks,
/// which other tools that use the clone may depend on.
fn confirm(question: &str, yes: bool) -> Result<()> {
    if yes {
        return Ok(());
    }

    if !std::io::stdin().is_terminal() {
        bail!("{question}\nThere is no terminal to ask on. Pass --yes to go on");
    }

    eprint!("{question}\nGo on? [y/N] ");

    let mut answer = String::new();

    std::io::stdin().read_line(&mut answer)?;

    if !matches!(answer.trim(), "y" | "Y" | "yes") {
        bail!("nothing was changed");
    }

    Ok(())
}

/// Makes a view of the plain clone that the command was run in. It shows the whole monorepo
/// until `git view switch`.
pub fn enable(yes: bool) -> Result<()> {
    let dir = git_dir()?;
    let mut repo = Repo::new(&dir)?;

    if repo.config("view.replace").is_some() {
        bail!("this clone is already a view");
    }

    top_dir()?;

    if repo.config("remote.origin.url").is_none() {
        bail!("this clone has no remote called origin, so there is no monorepo to make a view of");
    }

    if repo.config(&format!("remote.{REMOTE}.url")).is_some() {
        bail!(
            "this clone already has a remote called {REMOTE}, the name a view gives the monorepo"
        );
    }

    // A push in a view goes to the URL that the view fetches from.
    if repo.config("remote.origin.pushurl").is_some() {
        bail!("origin has a push URL of its own, which a view cannot use");
    }

    if repo.config("core.hooksPath").is_some() {
        bail!("core.hooksPath is set, so git would not run the hooks of a view");
    }

    // A switch removes every stand-in, and it could not tell these apart from them.
    if !repo.refs("refs/replace/")?.is_empty() {
        bail!("this clone has `git replace` refs of its own, and a view keeps its stand-ins there");
    }

    for name in CLIENT_HOOKS {
        if Path::new(&dir).join("hooks").join(name).exists() {
            bail!("this clone has a {name} hook of its own, and a view needs that hook");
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

    confirm(
        &format!(
            "This makes a view of the clone. The remote origin is renamed to {REMOTE}, origin becomes the view itself, and hooks and settings are added to .git. `git view disable` takes all of it back."
        ),
        yes,
    )?;

    // The steps are short and need no network. A cancel waits for them.
    cancel::ignore()?;

    let mut make = || -> Result<()> {
        adopt(&repo, "origin")?;
        repo.set_config(&[
            ("view.path", ""),
            ("view.branch", &branch),
            ("view.replace", "true"),
            ("remote.origin.url", &dir),
            ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
        ])?;

        install(&mut repo)?;
        fetch::offer(&repo, &[])?;

        fetch::copy_offer(&repo)
    };

    if let Err(error) = make() {
        step("making the view failed, so the clone is put back as it was");

        if let Err(failure) = unmake(&dir) {
            bail!("{error:#}\nputting the clone back failed too: {failure:#}");
        }

        return Err(error);
    }

    println!("this clone is a view now. `git view switch <path>` shows a project");

    Ok(())
}

/// Makes a plain clone of the view that the command was run in.
pub fn disable(yes: bool) -> Result<()> {
    let dir = view_dir()?;

    confirm(
        &format!(
            "This makes a plain clone of the view. The whole monorepo is shown, the remote {REMOTE} is renamed to origin, and the hooks and settings of the view are removed from .git."
        ),
        yes,
    )?;

    if Repo::new(&dir)?.view_path().is_some() {
        switch(None, None)?;
    }

    // Only the view knows where these files belong.
    if Path::new(&dir).join(PARKED).exists() {
        bail!(
            "untracked files are still in .git/{PARKED}, because other files were in their way. Move them out, then run this again"
        );
    }

    cancel::ignore()?;
    unmake(&dir)?;
    println!("this clone is a plain clone of the monorepo now");

    Ok(())
}

fn unset(repo: &Repo, key: &str, value: &str) -> Result<()> {
    let mut command = repo.command();

    command.args(["config", "--fixed-value", "--unset-all", key, value]);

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

/// Takes away what `enable` and `install` gave the clone in `dir`, which has to show the
/// whole monorepo. It also puts a clone back that `enable` only changed in part, so every
/// step leaves alone what is not there.
fn unmake(dir: &str) -> Result<()> {
    let repo = Repo::new(dir)?;
    let listed = "refs/remotes/origin/";
    let default = repo.config("view.branch");

    for name in CLIENT_HOOKS {
        remove_file(&Path::new(dir).join("hooks").join(name))?;
    }

    for name in ["pre-receive", "post-receive"] {
        remove_file(&Path::new(dir).join("view-hooks").join(name))?;
    }

    std::fs::remove_dir(Path::new(dir).join("view-hooks")).ok();

    for name in [LAYOUT, "view-settle", "view-map"] {
        remove_file(&Path::new(dir).join(name))?;
    }

    let mono: HashMap<String, ObjectId> = repo
        .refs(MONO)?
        .into_iter()
        .map(|(name, id)| (name.replacen(MONO, listed, 1), id))
        .collect();
    let mut edits = Vec::new();

    for prefix in [
        "refs/namespaces/view/",
        "refs/replace/",
        "refs/view/",
        CARRIED,
    ] {
        for (name, _) in repo.refs(prefix)? {
            edits.push(delete_ref(&name)?);
        }
    }

    // A view lists a branch that is not fetched as a placeholder. A plain clone does not list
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

    repo.update_packed_refs(edits)?;

    let section = format!("remote.{REMOTE}");
    let specs = repo.config_all(FETCH);

    if repo.config(&format!("{section}.url")).is_some() {
        if repo.config("remote.origin.url").is_some() {
            repo.output(&["config", "--remove-section", "remote.origin"], None)?;
        }

        repo.output(
            &["config", "--rename-section", &section, "remote.origin"],
            None,
        )?;

        unset(&repo, "remote.origin.pushurl", "push-to-origin-instead")?;

        if !specs.is_empty() {
            repo.output(&["config", "--unset-all", "remote.origin.fetch"], None)?;
        }

        for spec in specs {
            let shown = spec.replace(MONO, listed);

            repo.output(&["config", "--add", "remote.origin.fetch", &shown], None)?;
        }
    }

    if repo.config("view.replace").is_some() {
        repo.output(&["config", "--remove-section", "view"], None)?;
    }

    for (key, value) in [
        ("log.excludeDecoration", "refs/replace/"),
        ("log.excludeDecoration", "refs/namespaces/"),
        ("log.excludeDecoration", "refs/view/"),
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

            repo.output(&["symbolic-ref", &head, &target], None)?;
        }
    }

    Ok(())
}

/// The path that the hooks and settings of a view start this program by.
fn program() -> Result<PathBuf> {
    let exe = std::fs::canonicalize(std::env::current_exe()?)?;
    let path = std::env::var_os("PATH").unwrap_or_default();

    // A link on the PATH, such as the one of a nix profile, is stored as it is. An upgrade moves
    // the program and points the link at the new one.
    let link = std::env::split_paths(&path)
        .map(|folder| folder.join("git-view"))
        .filter(|link| link.is_absolute())
        .find(|link| std::fs::canonicalize(link).is_ok_and(|target| target == exe));

    Ok(link.unwrap_or(exe))
}

pub fn install(repo: &mut Repo) -> Result<()> {
    let exe = program()?;
    let path = exe
        .to_str()
        .context("the path of this program is not UTF-8")?;
    let me = format!("{} git-hook", quote(path));
    let hooks = Path::new(&repo.dir).join("view-hooks");
    let client_hooks = Path::new(&repo.dir).join("hooks");
    let marker = quote(&format!("{}/view-settle", repo.dir));
    let dir = quote(&repo.dir);

    std::fs::create_dir_all(&hooks)?;
    std::fs::create_dir_all(&client_hooks)?;

    for name in ["pre-receive", "post-receive"] {
        write_hook(
            &hooks.join(name),
            &format!("#!/bin/sh\nexec {me} {name} {dir}\n"),
        )?;
    }

    // Git runs reference-transaction on every ref update, so the shell part decides cheaply and
    // this program only starts when a push is waiting to be settled.
    let settle_hook = format!(
        "#!/bin/sh\n[ \"$1\" = committed ] && [ -f {marker} ] || exit 0\nexec {me} settle {dir}\n"
    );

    write_hook(&client_hooks.join("reference-transaction"), &settle_hook)?;

    // Git passes 1 as the third word for a checkout of a branch, and 0 for one of files.
    let checkout_hook =
        format!("#!/bin/sh\n[ \"$3\" = 1 ] || exit 0\nexec {me} post-checkout {dir} \"$2\"\n");

    write_hook(&client_hooks.join("post-checkout"), &checkout_hook)?;

    // A pull ends in a merge or a rebase, and both can bring a changed view.toml.
    for name in ["post-merge", "post-rewrite"] {
        let follow_hook = format!("#!/bin/sh\nexec {me} follow {dir}\n");

        write_hook(&client_hooks.join(name), &follow_hook)?;
    }

    repo.set_config(&[
        // Without this, `git log --decorate` reads every stand-in before it prints anything,
        // and labels every commit "replaced". Hiding those refs makes git show all the others,
        // so the refs that origin serves from are hidden as well.
        ("log.excludeDecoration", "refs/replace/"),
        ("log.excludeDecoration", "refs/namespaces/"),
        ("log.excludeDecoration", "refs/view/"),
        // Git then copies the note of a commit to what an amend or a rebase makes of it.
        // `git view switch` writes those notes.
        ("notes.rewriteRef", CARRIED),
        // `git checkout <branch>` looks the branch up through the fetch setting of every
        // remote, so it finds it under both and has to be told which one to use.
        ("checkout.defaultRemote", "origin"),
        ("remote.origin.uploadpack", &format!("{me} upload-pack")),
        ("remote.origin.receivepack", &format!("{me} receive-pack")),
        // Pushing a branch of the view straight to the monorepo would put view-layout commits
        // into it.
        (
            &format!("remote.{REMOTE}.pushurl"),
            "push-to-origin-instead",
        ),
    ])
}
