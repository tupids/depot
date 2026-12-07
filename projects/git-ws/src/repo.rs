//! The git directory of a workspace: its refs and config, and the git commands for what gitoxide
//! does not do.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{IsTerminal, Write};
use std::os::fd::AsFd;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anstream::{ColorChoice, eprint, eprintln};
use anyhow::{Context, Result, bail};
use gix::ObjectId;
use gix::refs::Target;
use gix::refs::file::transaction::PackedRefs;
use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog};

use crate::cancel;
use crate::layout::{Entry, Mappings, from_stored, parse_mappings};

pub const NAMESPACE: &str = "ws";

/// The remote of the monorepo. `origin` is the workspace itself.
pub const REMOTE: &str = "ws@origin";

/// The setting that names the branches fetched from the monorepo.
pub const FETCH: &str = "remote.ws@origin.fetch";

/// The branches of the monorepo as they were last fetched. Under refs/remotes/ git would list
/// them next to those of origin, in the monorepo's layout.
pub const MONO: &str = "refs/ws/origin/";

/// File in the git directory with the .workspace.toml that the workspace is laid out by. Every
/// commit is shown with these mappings, whatever its own .workspace.toml says, so a change of the
/// mappings is a change of one file and not of the folders they map.
pub const LAYOUT: &str = "workspace.toml";

/// The branches that `origin` offers. They are only moved after the stand-ins below them exist.
pub const HEADS: &str = "refs/namespaces/ws/refs/heads/";

/// Files in the git directory of a worktree with the stored path of the project it shows, and
/// with true if only its own .workspace.local.toml lays it out.
pub const VIEW_PATH: &str = "ws-path";
pub const VIEW_LOCAL: &str = "ws-local";

/// The stand-ins of a worktree, in a clone with more than one. worktrees.rs has the details.
pub const TARGETS: &str = "refs/worktree/ws/replace/";

/// A part of the output that has a style of its own.
#[derive(Clone, Copy)]
pub enum Paint {
    Tag,
    Error,
    Dim,
    Hash,
    Commit,
    Branch,
    Detached,
    Local,
    Added,
    Removed,
    Hint,
}

impl Paint {
    /// The git setting of the part, and its style without that setting. A part that git prints
    /// too has the setting and the default of git, so that it looks here as it does in
    /// `git log`, `git diff` and `git status`. Any other part has a `color.ws.<name>` of its own.
    /// Both are written as git writes its colors, which anstyle-git reads.
    fn setting(self) -> (&'static str, &'static str) {
        match self {
            Paint::Tag => ("color.ws.tag", "cyan"),
            Paint::Error => ("color.ws.error", "bold red"),
            Paint::Dim => ("color.ws.dim", "dim"),
            Paint::Hash => ("color.ws.hash", "yellow"),
            Paint::Commit => ("color.diff.commit", "yellow"),
            Paint::Branch => ("color.status.localbranch", "green"),
            Paint::Detached => ("color.status.nobranch", "red"),
            Paint::Local => ("color.ws.local", "magenta"),
            Paint::Added => ("color.diff.new", "green"),
            Paint::Removed => ("color.diff.old", "red"),
            Paint::Hint => ("color.advice.hint", "yellow"),
        }
    }
}

/// The `color.*` settings of the git config, read at the first thing that is painted. The
/// `color.ui` setting is among them and is handed to anstream, which looks at it each time it
/// opens a stream. Text is painted before the stream that prints it is opened.
fn color_settings() -> &'static HashMap<String, String> {
    static SETTINGS: OnceLock<HashMap<String, String>> = OnceLock::new();

    SETTINGS.get_or_init(|| {
        // Git is asked, so that the settings of the user count outside a repository too. The
        // command is not traced, because a line of the trace is painted as well.
        let listed = Command::new("git")
            .args(["config", "--get-regexp", r"^color\."])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_default();

        let settings: HashMap<String, String> = listed
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(key, value)| (key.to_lowercase(), value.to_string()))
            .collect();

        // The values that git takes for `color.ui`. Anything else is `auto`, the default of git.
        match settings
            .get("color.ui")
            .map(|ui| ui.to_lowercase())
            .as_deref()
        {
            Some("always") => ColorChoice::Always.write_global(),
            Some("never" | "false" | "no" | "off" | "0") => ColorChoice::Never.write_global(),
            _ => {}
        }

        settings
    })
}

/// Takes `--color` of a command, which counts before the `color.ui` of git.
pub fn use_colors(when: Option<clap::ColorChoice>) {
    // The settings are read first, because reading them hands `color.ui` to anstream.
    color_settings();

    match when {
        Some(clap::ColorChoice::Always) => ColorChoice::Always.write_global(),
        Some(clap::ColorChoice::Never) => ColorChoice::Never.write_global(),
        Some(clap::ColorChoice::Auto) => ColorChoice::Auto.write_global(),
        None => {}
    }
}

/// `text` in the style of `part`. The codes are always written. The streams and macros of
/// anstream take them out again where colors are not shown: in a pipe, with NO_COLOR, and
/// with TERM=dumb.
pub fn paint(part: Paint, text: &str) -> String {
    let (key, default) = part.setting();
    let set = color_settings().get(key);
    let style = set
        .and_then(|set| anstyle_git::parse(set).ok())
        .or_else(|| anstyle_git::parse(default).ok())
        .unwrap_or_default();

    format!("{style}{text}{style:#}")
}

/// The word that starts every message about what this program is doing.
pub fn tag() -> String {
    paint(Paint::Tag, "ws:")
}

/// `word` quoted for a shell command.
pub fn quote(word: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"@%+=:,./-_".contains(&byte);

    if !word.is_empty() && word.bytes().all(plain) {
        return word.to_string();
    }

    format!("'{}'", word.replace('\'', "'\"'\"'"))
}

/// Prints a line of the commands that `git ws enable` or `disable` is about to run. They are
/// dim, so that the question after them stands out.
pub fn list(change: &str) {
    let line = format!("  {change}");

    eprintln!("{}", paint(Paint::Dim, &line));
}

/// The moment this run started, if the variable GIT_WS_TRACE asks for the time of every step
/// and of every git command. It is a variable, so that the hooks of a pull or a push get it too.
pub fn traced() -> Option<Instant> {
    static START: OnceLock<Option<Instant>> = OnceLock::new();

    *START.get_or_init(|| {
        std::env::var_os("GIT_WS_TRACE")
            .is_some_and(|value| !value.is_empty() && value != "0")
            .then(Instant::now)
    })
}

/// The time since the start of a traced run, for the front of a line.
fn stamp(start: Instant) -> String {
    let stamp = format!("[{:7.3}s]", start.elapsed().as_secs_f64());

    paint(Paint::Dim, &stamp)
}

/// True once `--yes` has told the command not to ask before it goes on.
pub static YES: AtomicBool = AtomicBool::new(false);

/// Asks the person at the terminal whether the command goes on with what it has just said.
/// Nothing is asked after `--yes`. A script has nobody to ask, so `needed` says if it stops
/// there or goes on.
pub fn confirm(needed: bool) -> Result<()> {
    if YES.load(Ordering::Relaxed) {
        return Ok(());
    }

    if !std::io::stdin().is_terminal() {
        if needed {
            bail!("pass --yes to go on without a terminal");
        }

        return Ok(());
    }

    eprint!("Go on? [y/N] ");

    let mut answer = String::new();

    std::io::stdin().read_line(&mut answer)?;

    if !matches!(answer.trim(), "y" | "Y" | "yes") {
        bail!("stopped, and the workspace is as it was");
    }

    Ok(())
}

pub fn step(text: &str) {
    match traced() {
        Some(start) => eprintln!("{} {} {text}", tag(), stamp(start)),
        None => eprintln!("{} {text}", tag()),
    }
}

/// Prints what a traced run has come to. This is for the work that prints no step.
pub fn trace(text: &str) {
    if let Some(start) = traced() {
        let text = paint(Paint::Dim, text);

        eprintln!("{} {} {text}", tag(), stamp(start));
    }
}

/// Prints a command that has ended and the time it took, in a traced run.
pub fn trace_command(command: &Command, started: Instant) {
    if traced().is_none() {
        return;
    }

    // Every git command starts with the folder it runs in, and one can name hundreds of files.
    let mut words: Vec<_> = command
        .get_args()
        .map(|word| word.to_string_lossy())
        .collect();

    if words.first().is_some_and(|word| word == "-C") {
        words.drain(..2.min(words.len()));
    }

    let program = command.get_program().to_string_lossy();
    let shown: String = format!("{program} {}", words.join(" "))
        .chars()
        .take(120)
        .collect();

    trace(&format!(
        "  {:.3}s  {shown}",
        started.elapsed().as_secs_f64()
    ));
}

/// Prints the lines of a listing. A reader such as `head` closes the pipe before the end, and
/// `println!` panics then.
pub fn print_lines(lines: &[String]) {
    let mut out = anstream::stdout().lock();

    for line in lines {
        if writeln!(out, "{line}").is_err() {
            break;
        }
    }
}

/// An error of a hook that refuses what git is about to do. Any other error of a hook is a
/// failure of this program, and git goes on without the workspace.
#[derive(Debug)]
pub struct Refusal(String);

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

/// Turns `error` into a refusal, with the same message.
pub fn refusal(error: anyhow::Error) -> anyhow::Error {
    anyhow::Error::new(Refusal(format!("{error:#}")))
}

pub fn report(error: &anyhow::Error) {
    let word = paint(Paint::Error, "error:");

    eprintln!("{word} {error:#}");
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
    let started = Instant::now();
    let status = command.status()?;

    trace_command(&command, started);

    if !status.success() {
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

    let started = Instant::now();
    let mut child = command
        .spawn()
        .with_context(|| format!("could not start: {}", describe(&command)))?;

    if let Some(mut stdin) = child.stdin.take() {
        // A command that exits early closes its stdin, and its exit code reports that.
        stdin.write_all(input.unwrap_or_default()).ok();
    }

    let output = child.wait_with_output()?;

    trace_command(&command, started);

    Ok(output)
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
        message: "git ws".into(),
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

/// An update of the ref `name` to a symbolic ref to `target`.
pub fn symbolic_ref(name: &str, target: &str) -> Result<RefEdit> {
    let log = LogChange {
        mode: RefLog::AndReference,
        force_create_reflog: false,
        message: "git ws".into(),
    };

    Ok(RefEdit {
        change: Change::Update {
            log,
            expected: PreviousValue::Any,
            new: Target::Symbolic(target.try_into()?),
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
    // looked up inside refs/namespaces/ws/.
    git.clear_namespace();

    // Gitoxide notes who moved a branch in its reflog, and refuses to move it for a user
    // without a name and email in their git config.
    git.committer_or_set_fallback("git ws", "git-ws@localhost")?;

    Ok(git)
}

/// The workspace tree for a project's tree and the entries that the mappings show.
type Workspaces = HashMap<(ObjectId, Vec<Option<Entry>>), Option<ObjectId>>;

/// The git directory of a worktree of a workspace, with what has been worked out from it so far.
pub struct Repo {
    /// The git directory of the worktree. A linked worktree has its own, under the common one.
    pub dir: String,

    /// The git directory that all worktrees share, with the config, the objects and the refs.
    pub common: String,
    pub git: gix::Repository,
    from_client_hook: bool,
    layout: Mappings,

    /// True while `git ws enable` or `disable` lists what it is about to change. Each change
    /// to the clone is then printed as the git command for it, and nothing is changed.
    pub plans: bool,

    /// The changes that were listed while `plans` was true.
    pub planned: RefCell<Vec<String>>,
    pub(crate) workspaces: RefCell<Workspaces>,
}

impl Repo {
    pub fn new(dir: &str) -> Result<Self> {
        // The file is missing while the whole monorepo is shown, which has no mappings.
        let layout = std::fs::read(Path::new(dir).join(LAYOUT)).unwrap_or_default();
        let git = open(dir)?;
        let common = std::path::absolute(git.common_dir())?
            .to_str()
            .context("the path of this clone is not UTF-8")?
            .to_string();

        Ok(Self {
            dir: dir.to_string(),
            common,
            git,
            from_client_hook: false,
            layout: parse_mappings(&layout).into(),
            plans: false,
            planned: RefCell::new(Vec::new()),
            workspaces: RefCell::new(HashMap::new()),
        })
    }

    /// True if `change` is only to be listed, which this then does.
    pub fn plan(&self, change: &str) -> bool {
        if self.plans {
            self.planned.borrow_mut().push(change.to_string());
        }

        self.plans
    }

    pub fn layout(&self) -> Mappings {
        self.layout.clone()
    }

    /// Changes the mappings that this program translates with. The file is left alone.
    pub fn set_layout(&mut self, layout: Mappings) {
        self.layout = layout;

        // The trees worked out so far are in the old layout.
        self.workspaces.borrow_mut().clear();
    }

    /// True for the main worktree, which has the common git directory as its own.
    pub fn is_main(&self) -> bool {
        self.dir == self.common
    }

    /// The ref `name` of this program that belongs to this worktree alone. The main worktree
    /// keeps the one under refs/ws/ that earlier versions wrote.
    pub fn private_ref(&self, name: &str) -> String {
        if self.is_main() {
            format!("refs/ws/{name}")
        } else {
            format!("refs/worktree/ws/{name}")
        }
    }

    /// The stand-in of `commit` in the view of this worktree. A symbolic ref leads to the copy for
    /// a view without one, as worktrees.rs describes.
    pub fn stand_in(&self, commit: ObjectId) -> Result<Option<ObjectId>> {
        match self.find_ref(&format!("{TARGETS}{commit}"))? {
            Some(stand_in) => Ok(Some(stand_in)),
            None => self.find_ref(&format!("refs/replace/{commit}")),
        }
    }

    /// The commits that have a stand-in in this worktree, each with it.
    pub fn stand_ins(&self) -> Result<HashMap<ObjectId, ObjectId>> {
        let mut found = HashMap::new();

        for prefix in ["refs/replace/", TARGETS] {
            for (name, stand_in) in self.refs(prefix)? {
                found.insert(parse_id(name.trim_start_matches(prefix))?, stand_in);
            }
        }

        Ok(found)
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
        // because the workspace pushes to itself and already has every pushed object.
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
            .with_context(|| format!("this workspace has no remote called {REMOTE}"))
    }

    /// The project that the workspace shows. None while the whole monorepo is shown.
    pub fn workspace_path(&self) -> Option<String> {
        from_stored(&self.view_setting(VIEW_PATH, "ws.path")?)
    }

    /// The setting `file` of the view of this worktree. A main worktree from an earlier version
    /// has it in the config as `key`.
    pub fn view_setting(&self, file: &str, key: &str) -> Option<String> {
        match std::fs::read_to_string(Path::new(&self.dir).join(file)) {
            Ok(text) => Some(text),
            Err(_) if self.is_main() => self.config(key),
            Err(_) => None,
        }
    }

    /// Writes the view of this worktree: the stored path of its project, and whether only its own
    /// .workspace.local.toml lays it out.
    pub fn set_view(&self, path: &str, local: bool) -> Result<()> {
        if self.plan(&format!(
            "# the view of this worktree is set to {}",
            quote(path)
        )) {
            return Ok(());
        }

        std::fs::write(Path::new(&self.dir).join(VIEW_PATH), path)?;
        std::fs::write(
            Path::new(&self.dir).join(VIEW_LOCAL),
            if local { "true" } else { "false" },
        )?;

        Ok(())
    }

    pub fn shown_project(&self) -> Result<String> {
        self.workspace_path()
            .context("no project is shown here. Run `git ws switch <path>`")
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
        let path = Path::new(&self.common).join("config");
        let mut file =
            gix::config::File::from_path_no_includes(path.clone(), gix::config::Source::Local)?;
        let mut written: Vec<&str> = Vec::new();

        for (key, value) in values {
            let add = if written.contains(key) { "--add " } else { "" };

            self.plan(&format!("git config {add}{key} {}", quote(value)));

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

        if self.plans {
            return Ok(());
        }

        std::fs::write(&path, file.to_bstring())?;
        self.git = open(&self.dir)?;

        Ok(())
    }

    /// The names of the refs under `prefix`, symbolic ones too.
    pub fn ref_names(&self, prefix: &str) -> Result<Vec<String>> {
        let mut found = Vec::new();

        for reference in self.git.references()?.prefixed(prefix)? {
            let reference = reference
                .map_err(|error| anyhow::anyhow!("cannot read the refs under {prefix}: {error}"))?;

            found.push(reference.name().as_bstr().to_string());
        }

        Ok(found)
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
        // that are left to look at are all hidden. At the cut of a shallow workspace it lists a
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

        // The reflog of a branch that moves names the committer.
        let committer = self.git.committer().transpose()?;

        self.git
            .refs
            .transaction()
            .packed_refs(packed)
            .prepare(edits, fail, fail)?
            .commit(committer)?;

        Ok(())
    }
}

/// The git directory that all worktrees of the clone share.
pub fn common_dir() -> Result<String> {
    let found = gix::discover(".").ok().context("not in a git clone")?;
    let dir = std::fs::canonicalize(found.common_dir())?;

    Ok(dir
        .to_str()
        .context("the path of this clone is not UTF-8")?
        .to_string())
}

/// The git directory of the worktree that a client hook runs for. Git runs a client hook in the top
/// folder of the worktree, with GIT_DIR set for a linked one. `common` is the git directory that
/// the hooks were written with, which is the answer if neither is found.
pub fn hook_worktree(common: &str) -> String {
    let set = std::env::var_os("GIT_DIR").map(std::path::PathBuf::from);
    let found = set.or_else(|| Some(gix::discover(".").ok()?.git_dir().to_path_buf()));

    found
        .and_then(|dir| std::path::absolute(dir).ok())
        .and_then(|dir| dir.to_str().map(str::to_string))
        .unwrap_or_else(|| common.to_string())
}

/// The git directory of the worktree that a command runs in.
pub fn git_dir() -> Result<String> {
    let found = gix::discover(".").ok().context("not in a git clone")?;
    let dir = std::path::absolute(found.git_dir())?;

    Ok(dir
        .to_str()
        .context("the path of this clone is not UTF-8")?
        .to_string())
}

pub fn workspace_dir() -> Result<String> {
    let dir = git_dir()?;

    if Repo::new(&dir)?.config("ws.replace").is_none() {
        bail!("git ws is not enabled for this clone. Run `git ws enable`");
    }

    Ok(dir)
}

pub fn top_dir() -> Result<String> {
    let found = gix::discover(".")?;
    let top = found
        .workdir()
        .context("this workspace has no checked out files")?;
    let top = std::path::absolute(top)?;

    Ok(top
        .to_str()
        .context("the path of this workspace is not UTF-8")?
        .to_string())
}

/// Runs git on the checked out files of the workspace in `dir`.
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
