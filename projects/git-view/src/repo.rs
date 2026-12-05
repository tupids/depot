//! The git directory of a view: its refs and config, and the git commands for what gitoxide
//! does not do.

use std::collections::HashMap;
use std::io::Write;
use std::os::fd::AsFd;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use anyhow::{Context, Result, bail};
use gix::ObjectId;
use gix::refs::Target;
use gix::refs::file::transaction::PackedRefs;
use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog};

use crate::cancel;
use crate::layout::{Entry, Mappings, parse_mappings};

pub const NAMESPACE: &str = "view";

/// The remote of the monorepo. `origin` is the view itself.
pub const REMOTE: &str = "remote-origin";

/// The setting that names the branches fetched from the monorepo.
pub const FETCH: &str = "remote.remote-origin.fetch";

/// The branches of the monorepo as they were last fetched. Under refs/remotes/ git would list
/// them next to those of origin, in the monorepo's layout.
pub const MONO: &str = "refs/view/remote-origin/";

/// File in the git directory with the view.toml that the view is laid out by. Every commit
/// is shown with these mappings, whatever its own view.toml says, so a change of the mappings
/// is a change of one file and not of the folders they map.
pub const LAYOUT: &str = "view.toml";

/// The branches that `origin` offers. They are only moved after the stand-ins below them exist.
pub const HEADS: &str = "refs/namespaces/view/refs/heads/";

pub fn step(text: &str) {
    eprintln!("view: {text}");
}

/// A git command that reads every commit as it really is.
pub fn git_command() -> Command {
    let mut command = Command::new("git");

    // The stand-ins are for the user's git. This program translates between the layouts.
    command.env("GIT_NO_REPLACE_OBJECTS", "1");
    cancel::shield(&mut command);

    command
}

fn describe(command: &Command) -> String {
    let mut words = vec![command.get_program().to_string_lossy()];

    words.extend(command.get_args().map(|arg| arg.to_string_lossy()));

    words.join(" ")
}

pub fn run(mut command: Command) -> Result<()> {
    if !command.status()?.success() {
        bail!("failed: {}", describe(&command));
    }

    Ok(())
}

/// Runs a command with `input` on its stdin and collects what it prints.
pub fn capture(mut command: Command, input: Option<&[u8]>) -> Result<Output> {
    // Without input the command gets no stdin at all. During a fetch or a push, the stdin of
    // this program is the connection to git.
    command.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });

    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());

    let mut child = command
        .spawn()
        .with_context(|| format!("could not start: {}", describe(&command)))?;

    if let Some(mut stdin) = child.stdin.take() {
        // A command that exits early closes its stdin, and its exit code reports that.
        stdin.write_all(input.unwrap_or_default()).ok();
    }

    Ok(child.wait_with_output()?)
}

/// Output of git as text, without the newline at its end.
pub fn text(bytes: Vec<u8>) -> Result<String> {
    let text = String::from_utf8(bytes).context("git printed text that is not UTF-8")?;

    Ok(text.trim_end_matches('\n').to_string())
}

/// A copy of stderr for the stdout of a command. During a fetch, the stdout of this program is
/// the connection to git.
pub fn to_stderr() -> Result<Stdio> {
    Ok(Stdio::from(std::io::stderr().as_fd().try_clone_to_owned()?))
}

pub fn parse_id(hex: &str) -> Result<ObjectId> {
    ObjectId::from_hex(hex.as_bytes()).with_context(|| format!("{hex} is not a commit id"))
}

/// An update of the ref `name` to `id`. `expected` is the id it must have now.
pub fn set_ref(name: &str, id: ObjectId, expected: Option<ObjectId>) -> Result<RefEdit> {
    let log = LogChange {
        mode: RefLog::AndReference,
        force_create_reflog: false,
        message: "git view".into(),
    };

    let expected = match expected {
        Some(id) => PreviousValue::MustExistAndMatch(Target::Object(id)),
        None => PreviousValue::Any,
    };

    Ok(RefEdit {
        change: Change::Update {
            log,
            expected,
            new: Target::Object(id),
        },
        name: name.try_into()?,
        deref: false,
    })
}

pub fn delete_ref(name: &str) -> Result<RefEdit> {
    let change = Change::Delete {
        expected: PreviousValue::Any,
        log: RefLog::AndReference,
    };

    Ok(RefEdit {
        change,
        name: name.try_into()?,
        deref: false,
    })
}

/// The updates that turn the refs `now` into the refs `wanted`.
pub fn ref_changes(
    now: &HashMap<String, ObjectId>,
    wanted: &HashMap<String, ObjectId>,
) -> Result<Vec<RefEdit>> {
    let mut edits = Vec::new();

    for (name, id) in wanted {
        if now.get(name) != Some(id) {
            edits.push(set_ref(name, *id, None)?);
        }
    }

    for name in now.keys().filter(|name| !wanted.contains_key(*name)) {
        edits.push(delete_ref(name)?);
    }

    Ok(edits)
}

fn open(dir: &str) -> Result<gix::Repository> {
    // The stand-ins are for the user's git. This program has to read every commit as it
    // really is.
    let options = gix::open::Options::default().config_overrides(["core.useReplaceRefs=false"]);
    let mut git = gix::open_opts(dir, options).with_context(|| format!("cannot open {dir}"))?;

    // A walk over the history reads the same packed commits and trees many times.
    git.object_cache_size_if_unset(64 * 1024 * 1024);

    // Git sets GIT_NAMESPACE for the hooks of a push. With it, every ref name here would be
    // looked up inside refs/namespaces/view/.
    git.clear_namespace();

    // Gitoxide notes who moved a branch in its reflog, and refuses to move it for a user
    // without a name and email in their git config.
    git.committer_or_set_fallback("git view", "git-view@localhost")?;

    Ok(git)
}

/// The git directory of a view, with what has been worked out from it so far.
pub struct Repo {
    pub dir: String,
    pub git: gix::Repository,
    from_client_hook: bool,
    layout: Mappings,
    pub(crate) views: HashMap<(ObjectId, Vec<Option<Entry>>), Option<ObjectId>>,
}

impl Repo {
    pub fn new(dir: &str) -> Result<Self> {
        // The file is missing while the whole monorepo is shown, which has no mappings.
        let layout = std::fs::read(Path::new(dir).join(LAYOUT)).unwrap_or_default();

        Ok(Self {
            dir: dir.to_string(),
            git: open(dir)?,
            from_client_hook: false,
            layout: parse_mappings(&layout).into(),
            views: HashMap::new(),
        })
    }

    pub fn layout(&self) -> Mappings {
        self.layout.clone()
    }

    /// Changes the mappings that this program translates with. The file is left alone.
    pub fn set_layout(&mut self, layout: Mappings) {
        self.layout = layout;

        // The trees worked out so far are in the old layout.
        self.views.clear();
    }

    /// For a hook that git runs in the user's checkout.
    pub fn from_client_hook(dir: &str) -> Result<Self> {
        Ok(Self {
            from_client_hook: true,
            ..Self::new(dir)?
        })
    }

    pub fn command(&self) -> Command {
        let mut command = git_command();

        command.args(["-C", &self.dir]);

        // During a push, git points these at a quarantine folder for new objects. Gitoxide
        // does not know that folder, so git has to write where gitoxide reads. Nothing is lost,
        // because the view pushes to itself and already has every pushed object.
        command
            .env_remove("GIT_OBJECT_DIRECTORY")
            .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
            .env_remove("GIT_QUARANTINE_PATH");

        // A client-side hook gets GIT_DIR relative to the worktree, which breaks `git -C`.
        if self.from_client_hook {
            command
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE");
        }

        command
    }

    pub fn output(&self, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>> {
        let mut command = self.command();

        command.args(args);

        let output = capture(command, input)?;

        if !output.status.success() {
            let printed = String::from_utf8_lossy(&output.stdout);
            let errors = String::from_utf8_lossy(&output.stderr);

            bail!(
                "git {} failed in {}:\n{printed}{errors}",
                args.join(" "),
                self.dir
            );
        }

        Ok(output.stdout)
    }

    pub fn mono_url(&self) -> Result<String> {
        self.config(&format!("remote.{REMOTE}.url"))
            .with_context(|| format!("this view has no remote called {REMOTE}"))
    }

    /// The project that the view shows. None while the whole monorepo is shown.
    pub fn view_path(&self) -> Option<String> {
        self.config("view.path").filter(|path| !path.is_empty())
    }

    pub fn shown_project(&self) -> Result<String> {
        self.view_path()
            .context("the whole monorepo is shown here. `git view switch <path>` shows a project")
    }

    pub fn config(&self, key: &str) -> Option<String> {
        self.git
            .config_snapshot()
            .string(key)
            .map(|value| value.to_string())
    }

    pub fn config_all(&self, key: &str) -> Vec<String> {
        let values = self
            .git
            .config_snapshot()
            .plumbing()
            .strings(key)
            .unwrap_or_default();

        values.iter().map(|value| value.to_string()).collect()
    }

    /// Writes settings into the config file of the repo. A key that is given more than once
    /// gets all of its values.
    pub fn set_config(&mut self, values: &[(&str, &str)]) -> Result<()> {
        let path = Path::new(&self.dir).join("config");
        let mut file =
            gix::config::File::from_path_no_includes(path.clone(), gix::config::Source::Local)?;
        let mut written: Vec<&str> = Vec::new();

        for (key, value) in values {
            if written.contains(key) {
                let (section, name) = key
                    .rsplit_once('.')
                    .with_context(|| format!("{key} has no section"))?;
                let (section, subsection) = section
                    .split_once('.')
                    .map_or((section, None), |(section, sub)| (section, Some(sub)));
                let subsection: Option<&gix::bstr::BStr> = subsection.map(Into::into);

                file.section_mut_or_create_new(section, subsection)?
                    .push(name, *value)?;
            } else {
                file.set_raw_value(key, *value)?;
                written.push(key);
            }
        }

        std::fs::write(&path, file.to_bstring())?;
        self.git = open(&self.dir)?;

        Ok(())
    }

    /// Names and ids of the refs under `prefix`. A symbolic ref like origin/HEAD is left out.
    pub fn refs(&self, prefix: &str) -> Result<Vec<(String, ObjectId)>> {
        let mut found = Vec::new();

        for reference in self.git.references()?.prefixed(prefix)? {
            let reference = reference
                .map_err(|error| anyhow::anyhow!("cannot read the refs under {prefix}: {error}"))?;

            if let Some(id) = reference.try_id() {
                found.push((reference.name().as_bstr().to_string(), id.detach()));
            }
        }

        Ok(found)
    }

    /// The commits under `tips` that are not under any of `hidden`, each with its parents,
    /// parents before the commits made on top of them.
    pub fn ahead(
        &self,
        tips: &[ObjectId],
        hidden: &[ObjectId],
    ) -> Result<Vec<(ObjectId, Vec<ObjectId>)>> {
        if tips.is_empty() {
            return Ok(Vec::new());
        }

        // Gitoxide's walk first goes through everything under the hidden commits, which is the
        // whole history of every branch of the monorepo. Git stops soon after the commits
        // that are left to look at are all hidden. At the cut of a shallow view it lists a
        // commit without the parents that were never fetched.
        let wanted = tips.iter().map(|id| format!("{id}\n"));
        let unwanted = hidden.iter().map(|id| format!("^{id}\n"));
        let input: String = wanted.chain(unwanted).collect();
        let walk = [
            "rev-list",
            "--topo-order",
            "--reverse",
            "--parents",
            "--stdin",
        ];

        let listing = text(self.output(&walk, Some(input.as_bytes()))?)?;
        let mut found = Vec::new();

        for line in listing.lines() {
            let mut ids = line.split(' ').map(parse_id);
            let commit = ids.next().context("git listed a commit without an id")??;

            found.push((commit, ids.collect::<Result<_>>()?));
        }

        Ok(found)
    }

    pub fn find_ref(&self, name: &str) -> Result<Option<ObjectId>> {
        Ok(self
            .git
            .try_find_reference(name)?
            .and_then(|reference| reference.try_id().map(|id| id.detach())))
    }

    pub fn update_refs(&self, edits: Vec<RefEdit>) -> Result<()> {
        self.git.edit_references(edits)?;

        Ok(())
    }

    /// Like update_refs, for many refs at once. They are written into the packed-refs file.
    pub fn update_packed_refs(&self, edits: Vec<RefEdit>) -> Result<()> {
        // One file for each of thousands of stand-ins would slow down every git command, and
        // git would pack them in the background one ref at a time.
        let packed = PackedRefs::DeletionsAndNonSymbolicUpdatesRemoveLooseSourceReference(
            Box::new(&self.git.objects),
        );

        let fail = gix::lock::acquire::Fail::Immediately;

        self.git
            .refs
            .transaction()
            .packed_refs(packed)
            .prepare(edits, fail, fail)?
            .commit(None)?;

        Ok(())
    }
}

pub fn git_dir() -> Result<String> {
    let found = gix::discover(".")
        .ok()
        .context("this folder is not in a git clone")?;
    let dir = std::path::absolute(found.common_dir())?;

    Ok(dir
        .to_str()
        .context("the path of this clone is not UTF-8")?
        .to_string())
}

pub fn view_dir() -> Result<String> {
    let dir = git_dir()?;

    if Repo::new(&dir)?.config("view.replace").is_none() {
        bail!(
            "this clone is not a view. `git view enable` makes it one, and `git view disable` makes it a plain clone again"
        );
    }

    Ok(dir)
}

pub fn top_dir() -> Result<String> {
    let found = gix::discover(".")?;
    let top = found
        .workdir()
        .context("this view has no checked out files")?;
    let top = std::path::absolute(top)?;

    Ok(top
        .to_str()
        .context("the path of this view is not UTF-8")?
        .to_string())
}

/// Runs git on the checked out files of the view in `dir`.
pub fn worktree(dir: &str, args: &[&str]) -> Result<String> {
    let mut command = git_command();

    // Every other git command of this program reads the real commits. The checked out files
    // match the stand-ins.
    command
        .env_remove("GIT_NO_REPLACE_OBJECTS")
        .args(["-C", dir])
        .args(args);

    let output = capture(command, None)?;

    if !output.status.success() {
        bail!(
            "git {} failed:\n{}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    text(output.stdout)
}
