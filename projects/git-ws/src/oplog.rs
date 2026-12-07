//! The op log: every state that the clone has shown, for `git ws op` and `git ws switch -`.

use std::collections::HashMap;

use anyhow::{Context, Result, anyhow};
use gix::ObjectId;
use gix::date::Time;
use gix::date::time::{CustomFormat, format};
use gix::objs::tree::{Entry, EntryKind};
use gix::objs::{Kind, Tree, Write};
use gix::refs::Target;
use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog};

use crate::layout::project;
use crate::push::mono_of;
use crate::repo::{Paint, Repo, paint, step};

/// The ref of each worktree whose reflog is the op log, as `Repo::private_ref` names it. It points
/// at a commit for the newest state, whose tree has `rev` as a link to the commit that was checked
/// out, `head` as a file with the name of the branch or `detached`, and `view` as a file with the
/// view. A state of the whole monorepo has no `view`. The reflog message of an entry is its
/// action. So `git reflog show refs/ws/state` lists the op log of the main worktree, and git
/// expires it like any other reflog.
pub const STATE: &str = "state";

/// Set for the git commands that a `git ws` command runs. The command writes one entry of its
/// own at its end, so the hooks under it write none.
pub const QUIET: &str = "GIT_WS_OP";

const DETACHED: &str = "detached";

#[derive(Clone, PartialEq, Eq)]
pub enum HeadState {
    /// The full name of the branch, such as refs/heads/main.
    Branch(String),
    Detached,
}

impl HeadState {
    fn stored(&self) -> &str {
        match self {
            HeadState::Branch(name) => name,
            HeadState::Detached => DETACHED,
        }
    }
}

#[derive(Clone)]
pub struct OplogEntry {
    /// The blob of the view, which `view_spec` writes. None for the whole monorepo.
    pub view: Option<ObjectId>,

    /// The monorepo commit that was checked out.
    pub rev: ObjectId,
    pub head: HeadState,

    /// What made the state, such as `switch /projects/a` or `commit`.
    pub action: String,
    pub time: Time,
}

/// The formats of `git ws op log --date`, named as git names them.
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum DateFormat {
    Relative,
    Iso,
    IsoStrict,
    Unix,
    Local,
    Short,
}

/// The text of the view that shows the project at `location` by `mappings`. The same view gives
/// the same text, so the hash of its blob names the view.
pub fn view_spec(location: &str, mappings: &[(String, String)]) -> Result<Vec<u8>> {
    let mut mapped = toml::Table::new();
    let mut left_out = Vec::new();

    for (key, value) in mappings {
        if value.is_empty() {
            left_out.push(key.clone());
        } else {
            mapped.insert(key.clone(), toml::Value::String(format!("/{value}")));
        }
    }

    let mut spec = toml::Table::new();

    spec.insert("location".to_string(), format!("/{location}").into());
    spec.insert("sparse-exclude".to_string(), left_out.into());
    spec.insert("mappings".to_string(), mapped.into());

    Ok(toml::to_string(&spec)?.into_bytes())
}

/// The project of the view `view`, and the .workspace.toml text that lays it out.
pub fn read_view(repo: &Repo, view: ObjectId) -> Result<(String, Vec<u8>)> {
    let not_a_view = || format!("{view} is not a view");
    let text = String::from_utf8(repo.read_blob(view)?).with_context(not_a_view)?;
    let mut spec: toml::Table = toml::from_str(&text).with_context(not_a_view)?;
    let location = spec.remove("location");
    let location = location
        .as_ref()
        .and_then(|location| project(location.as_str()?))
        .with_context(not_a_view)?;

    Ok((location, toml::to_string(&spec)?.into_bytes()))
}

/// What the clone shows now. Its rev is the monorepo commit that a push would make of the
/// commit that is checked out, which is the same in every view.
pub fn current(repo: &mut Repo) -> Result<OplogEntry> {
    let location = repo.workspace_path();
    let head = repo.git.head_id()?.detach();

    // A commit that a push would refuse has no monorepo commit. The error is for the push.
    let rev = mono_of(repo, head, location.as_deref())
        .ok()
        .flatten()
        .unwrap_or(head);

    let view = match &location {
        Some(location) => {
            let spec = view_spec(location, &repo.layout())?;

            Some(repo.git.write_blob(spec)?.detach())
        }
        None => None,
    };

    let head = match repo.git.head_name()? {
        Some(name) => HeadState::Branch(name.as_bstr().to_string()),
        None => HeadState::Detached,
    };

    Ok(OplogEntry {
        view,
        rev,
        head,
        action: String::new(),
        time: Time::now_local_or_utc(),
    })
}

/// The entries of the op log, the newest first.
pub fn entries(repo: &Repo) -> Result<Vec<OplogEntry>> {
    let Some(state) = repo.git.try_find_reference(&repo.private_ref(STATE))? else {
        return Ok(Vec::new());
    };

    let mut log = state.log_iter();
    let Some(lines) = log.rev()? else {
        return Ok(Vec::new());
    };

    let mut found = Vec::new();

    for line in lines {
        let line = line.map_err(|error| anyhow!("cannot read the op log: {error}"))?;
        let state = line.new_oid;
        let incomplete = || format!("the state {state} of the op log is incomplete");
        let rev = repo.entry(state, "rev")?.with_context(incomplete)?.oid;
        let head = repo.entry(state, "head")?.with_context(incomplete)?.oid;
        let head = String::from_utf8(repo.read_blob(head)?).with_context(incomplete)?;

        found.push(OplogEntry {
            view: repo.entry(state, "view")?.map(|view| view.oid),
            rev,
            head: if head == DETACHED {
                HeadState::Detached
            } else {
                HeadState::Branch(head)
            },
            action: line.message.to_string(),
            time: line.signature.time,
        });
    }

    Ok(found)
}

/// Writes what the clone shows now as the newest entry, with `action` as what made it. Without
/// `forced`, nothing is written if the newest entry has the same view, rev and head. Nothing is
/// written under a `git ws` command either, which writes its own entry.
pub fn record(repo: &mut Repo, action: &str, forced: bool) -> Result<()> {
    if std::env::var_os(QUIET).is_some() {
        return Ok(());
    }

    let now = current(repo)?;
    let file = |name: &str, oid: ObjectId, kind: EntryKind| Entry {
        mode: kind.into(),
        filename: name.into(),
        oid,
    };

    // Git wants the entries of a tree sorted by name.
    let mut shown = vec![
        file(
            "head",
            repo.git.write_blob(now.head.stored())?.detach(),
            EntryKind::Blob,
        ),
        file("rev", now.rev, EntryKind::Commit),
    ];

    shown.extend(now.view.map(|view| file("view", view, EntryKind::Blob)));

    let tree = repo.git.write_object(Tree { entries: shown })?.detach();
    let state_ref = repo.private_ref(STATE);
    let newest = repo.find_ref(&state_ref)?;

    if !forced && newest.is_some_and(|newest| repo.tree_of(newest).ok() == Some(tree)) {
        return Ok(());
    }

    // The commit has no parent, so an entry that the reflog has dropped is not kept by a later
    // one. Its author is this program, because the user did not write it.
    let who = format!(
        "git ws <git-ws@localhost> {}",
        now.time.format_or_unix(format::RAW)
    );
    let commit = format!("tree {tree}\nauthor {who}\ncommitter {who}\n\n{action}\n");
    let state = repo
        .git
        .objects
        .write_buf(Kind::Commit, commit.as_bytes())?;

    let log = LogChange {
        mode: RefLog::AndReference,
        force_create_reflog: true,
        message: action.into(),
    };

    repo.update_refs(vec![RefEdit {
        change: Change::Update {
            log,
            expected: PreviousValue::Any,
            new: Target::Object(state),
        },
        name: state_ref.as_str().try_into()?,
        deref: false,
    }])
}

/// The action of an entry that git made, from the message that git wrote for it in the reflog of
/// HEAD: its first word, and for a checkout what was checked out.
fn git_action(message: &str) -> String {
    let (operation, rest) = message.split_once(':').unwrap_or((message, ""));
    let verb = operation.split(' ').next().unwrap_or_default();

    match (verb, rest.rsplit_once(" to ")) {
        ("checkout", Some((_, target))) => format!("checkout {target}"),
        // The column of the action is never empty.
        ("", _) => "git".to_string(),
        _ => verb.to_string(),
    }
}

/// Writes an entry for what the clone shows now, if git has changed it since the newest entry.
/// The hooks of a workspace run this, and so does every `git ws` command that reads the op log,
/// because git has no hook for a reset.
pub fn sync(repo: &mut Repo) -> Result<()> {
    let message = {
        let mut log = repo.git.head()?.log_iter();

        match log.rev()?.and_then(|mut lines| lines.next()) {
            Some(Ok(line)) => line.message.to_string(),
            _ => String::new(),
        }
    };

    record(repo, &git_action(&message), false)
}

/// The entry that the `op undo` or `op redo` entry at `index` went back to. Its action has the
/// place of that entry as it was just before the entry at `index` was written.
pub fn undone(index: usize, action: &str) -> Option<usize> {
    let place = action
        .strip_prefix("op undo @{")
        .or_else(|| action.strip_prefix("op redo @{"))?
        .strip_suffix('}')?;

    Some(index + 1 + place.parse::<usize>().ok()?)
}

/// The action of the entry at `index` as it is printed. An undo or a redo names the entry it
/// went back to by where that entry is now.
fn shown_action(index: usize, action: &str) -> String {
    match undone(index, action) {
        Some(target) => format!("{} @{{{target}}}", &action[..7]),
        None => action.to_string(),
    }
}

fn ago(seconds: i64) -> String {
    let (count, unit) = match seconds {
        ..60 => (seconds.max(0), "second"),
        60..3600 => (seconds / 60, "minute"),
        3600..86400 => (seconds / 3600, "hour"),
        _ => (seconds / 86400, "day"),
    };

    let plural = if count == 1 { "" } else { "s" };

    format!("{count} {unit}{plural} ago")
}

fn shown_time(time: Time, date: DateFormat, now: Time) -> String {
    match date {
        DateFormat::Relative => ago(now.seconds - time.seconds),
        DateFormat::Iso => time.format_or_unix(format::ISO8601),
        DateFormat::IsoStrict => time.format_or_unix(format::ISO8601_STRICT),
        DateFormat::Unix => time.seconds.to_string(),
        DateFormat::Short => time.format_or_unix(format::SHORT),
        // shortcut: the offset of now is taken for every entry, so one from before a clock change
        // is an hour off. Upgrade with the time zone database when that matters.
        DateFormat::Local => Time::new(time.seconds, now.offset)
            .format_or_unix(CustomFormat::new("%a %b %-d %H:%M:%S %Y")),
    }
}

/// A hash as git shortens it: `core.abbrev` digits, and more where that many are not unique.
fn short(repo: &Repo, oid: ObjectId) -> String {
    use gix::prelude::ObjectIdExt;

    // A commit that git has pruned since cannot be measured against the others.
    oid.attach(&repo.git).shorten().map_or_else(
        |_| oid.to_hex_with_len(7).to_string(),
        |prefix| prefix.to_string(),
    )
}

/// The locations of views that were read for a listing. One that cannot be read is a `?`.
#[derive(Default)]
pub struct Locations(HashMap<ObjectId, String>);

impl Locations {
    fn of(&mut self, repo: &Repo, view: ObjectId) -> &str {
        self.0
            .entry(view)
            .or_insert_with(|| match read_view(repo, view) {
                Ok((location, _)) => format!("/{location}"),
                Err(error) => {
                    step(&format!("warning: {error:#}"));

                    "?".to_string()
                }
            })
    }
}

/// The view, the rev and the head of `entry` as `git ws op log` prints them, each as plain text
/// to measure and as painted text.
fn cells(repo: &Repo, entry: &OplogEntry, locations: &mut Locations) -> [(String, String); 3] {
    let view = match entry.view {
        Some(view) => {
            let oid = short(repo, view);
            let location = locations.of(repo, view);

            (
                format!("{oid} {location}"),
                format!("{} {location}", paint(Paint::Hash, &oid)),
            )
        }
        None => ("*".to_string(), paint(Paint::Dim, "*")),
    };

    let rev = short(repo, entry.rev);
    let head = match &entry.head {
        HeadState::Branch(name) => {
            let name = name.strip_prefix("refs/heads/").unwrap_or(name);

            (name.to_string(), paint(Paint::Branch, name))
        }
        HeadState::Detached => (DETACHED.to_string(), paint(Paint::Detached, DETACHED)),
    };

    [view, (rev.clone(), paint(Paint::Commit, &rev)), head]
}

/// The first line of `git ws status`: a line of the op log without what names the entry.
pub fn shown(repo: &Repo, entry: &OplogEntry) -> String {
    let painted = cells(repo, entry, &mut Locations::default()).map(|(_, painted)| painted);

    painted.join("  ")
}

/// The lines of `git ws op log` for `entries`, which are the newest of the op log.
pub fn listing(repo: &Repo, entries: &[OplogEntry], date: DateFormat) -> Vec<String> {
    let now = Time::now_local_or_utc();
    let mut locations = Locations::default();
    let mut rows = Vec::new();

    for (index, entry) in entries.iter().enumerate() {
        let selector = format!("@{{{index}}}");
        let time = shown_time(entry.time, date, now);
        let action = shown_action(index, &entry.action);
        let [view, rev, head] = cells(repo, entry, &mut locations);

        rows.push([
            (selector.clone(), selector),
            view,
            rev,
            head,
            (time.clone(), paint(Paint::Dim, &time)),
            (action.clone(), action),
        ]);
    }

    let width = |column: usize| {
        let cells = rows.iter().map(|row| row[column].0.chars().count());

        cells.max().unwrap_or(0)
    };

    let widths: Vec<usize> = (0..5).map(width).collect();

    let line = |row: &[(String, String); 6]| {
        let mut line = String::new();

        for ((plain, painted), width) in row.iter().zip(&widths) {
            let gap = width - plain.chars().count() + 2;

            line.push_str(&format!("{painted}{:gap$}", ""));
        }

        // The action is the last column, so nothing is padded after it.
        line + &row[5].1
    };

    rows.iter().map(line).collect()
}

/// The lines of `git ws op log --porcelain`. The fields stay as they are from one version to
/// the next, and a new field goes at the end.
pub fn porcelain(repo: &Repo, entries: &[OplogEntry]) -> Vec<String> {
    let mut locations = Locations::default();
    let line = |(index, entry): (usize, &OplogEntry)| {
        let view = match entry.view {
            Some(view) => format!("{view}\t{}", locations.of(repo, view)),
            None => "*\t*".to_string(),
        };

        format!(
            "{index}\t{view}\t{}\t{}\t{}\t{}",
            entry.rev,
            entry.head.stored(),
            entry.time.seconds,
            shown_action(index, &entry.action)
        )
    };

    entries.iter().enumerate().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_action_is_the_first_word_of_the_reflog_message() {
        let actions = [
            ("checkout: moving from main to topic", "checkout topic"),
            ("commit (amend): a subject: with a colon", "commit"),
            (
                "pull --rebase (finish): returning to refs/heads/main",
                "pull",
            ),
            ("merge topic: Fast-forward", "merge"),
            ("reset: moving to HEAD~1", "reset"),
            ("", "git"),
        ];

        for (message, action) in actions {
            assert_eq!(git_action(message), action);
        }
    }

    #[test]
    fn undo_entry_names_its_target_by_where_it_is_now() {
        assert_eq!(undone(0, "op undo @{1}"), Some(2));
        assert_eq!(undone(3, "op redo @{0}"), Some(4));
        assert_eq!(undone(0, "op restore @{1}"), None);
        assert_eq!(shown_action(2, "op undo @{1}"), "op undo @{4}");
        assert_eq!(shown_action(2, "switch /a"), "switch /a");
    }
}
