//! Translating trees and commits between the layout of the monorepo and the layout of a workspace.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;

use anyhow::{Context, Result, anyhow, bail};
use gix::ObjectId;
use gix::objs::tree::{EntryKind, EntryMode};
use gix::objs::{Find, Kind, Write};
use serde::Deserialize;

use crate::push::read_carried;
use crate::repo::{MONO, Repo, capture, parse_id, refusal, text};

/// (key, value) pairs of a .workspace.toml, parent keys before the keys nested inside them.
pub type Mappings = Rc<Vec<(String, String)>>;

/// The object that a tree holds under one name.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Entry {
    pub mode: EntryMode,
    pub oid: ObjectId,
}

impl Entry {
    fn tree(oid: ObjectId) -> Self {
        Self {
            mode: EntryKind::Tree.into(),
            oid,
        }
    }
}

/// The .workspace.toml of a project. A key of `mappings` is a path in the workspace, and its value
/// is the path in the monorepo that is shown there. `sparse-exclude` lists patterns for folders of the
/// project that its workspace leaves out, such as a project of its own inside it. `generated`
/// names the command that writes the file, which `git ws edit` then leaves alone. `metadata` is
/// for other tools, and anything may be in it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceToml {
    #[serde(default)]
    mappings: BTreeMap<String, String>,
    #[serde(default, rename = "sparse-exclude")]
    exclude: Vec<String>,
    #[serde(default, rename = "generated")]
    _generated: Option<String>,
    #[serde(default, rename = "metadata")]
    _metadata: serde::de::IgnoredAny,
}

/// The key of a layout file that lists the folders of the project that its workspace leaves out.
pub const SPARSE_EXCLUDE: &str = "sparse-exclude";

/// Name of the file that adds mappings in one checkout. It is in the project's folder next to
/// .workspace.toml, and git does not track it.
pub const LOCAL: &str = ".workspace.local.toml";

/// The .workspace.toml text of `text` with the mappings of the checkout's own `local` file added.
/// A path that both files map is an error, because neither could be chosen over the other.
pub fn with_local(text: &[u8], local: &[u8]) -> Result<Vec<u8>> {
    let parse = |name: &str, text: &[u8]| -> Result<WorkspaceToml> {
        let text = std::str::from_utf8(text).with_context(|| format!("{name} is not UTF-8"))?;

        toml::from_str(text).with_context(|| name.to_string())
    };

    let shared = parse(".workspace.toml", text)?;
    let own = parse(LOCAL, local)?;
    let mut mappings = shared.mappings;

    for (key, value) in own.mappings {
        if mappings.contains_key(&key) {
            bail!("{LOCAL} maps '{key}', which .workspace.toml maps too");
        }

        mappings.insert(key, value);
    }

    let exclude = [shared.exclude, own.exclude].concat();
    let mut merged = toml::Table::new();

    merged.insert(SPARSE_EXCLUDE.to_string(), toml::Value::try_from(exclude)?);
    merged.insert("mappings".to_string(), toml::Value::try_from(mappings)?);

    Ok(toml::to_string(&merged)?.into_bytes())
}

/// `path` in normal form. None if it is empty, absolute or has a `..` in it.
pub fn relative(path: &str) -> Option<String> {
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();

    if parts.is_empty() || path.starts_with('/') || parts.contains(&"..") {
        return None;
    }

    Some(parts.join("/"))
}

/// A path from the top of the monorepo in normal form. It may start with a slash, as
/// `git ws op log` prints it.
pub fn from_top(path: &str) -> Option<String> {
    relative(path.strip_prefix('/').unwrap_or(path))
}

/// The folder of a project as a command names it. A lone slash is the root of the monorepo,
/// which has the empty path.
pub fn project(path: &str) -> Option<String> {
    if path == "/" {
        return Some(String::new());
    }

    from_top(path)
}

/// `path` as the config of a clone keeps it. The empty text is the whole
/// monorepo there, so the root of the monorepo is kept as a slash.
pub fn stored(path: Option<&str>) -> &str {
    match path {
        None => "",
        Some("") => "/",
        Some(path) => path,
    }
}

/// The reverse of `stored`.
pub fn from_stored(text: &str) -> Option<String> {
    match text {
        "" => None,
        "/" => Some(String::new()),
        path => Some(path.to_string()),
    }
}

/// The patterns for the folders of the project that a layout leaves out. `parse_mappings` gives
/// each one as a key with an empty value.
fn excluded(mappings: &[(String, String)]) -> impl Iterator<Item = &str> {
    mappings
        .iter()
        .filter(|(_, value)| value.is_empty())
        .map(|(key, _)| key.as_str())
}

/// True if the file or folder name `name` fits one part of a pattern. A `*` and a `?` stay
/// inside one name, as in a shell.
fn fits(part: &str, name: &str) -> bool {
    gix::glob::wildmatch(
        part.into(),
        name.into(),
        gix::glob::wildmatch::Mode::empty(),
    )
}

/// True if `pattern` names the folder `path`, or a folder that `path` is in. A pattern only
/// names folders, so a file is covered by a folder above it and never by its own name.
fn covers(pattern: &str, path: &str, is_folder: bool) -> bool {
    let mut names = path.split('/');
    let inside = pattern
        .split('/')
        .all(|part| names.next().is_some_and(|name| fits(part, name)));

    inside && (is_folder || names.next().is_some())
}

/// True if a layout leaves something out that is inside `folder`, a path of the monorepo. Such
/// a folder cannot be put into the workspace as a whole.
pub fn hides_inside(project: &str, mappings: &[(String, String)], folder: &str) -> bool {
    let Some(folder) = below(project, folder) else {
        return false;
    };

    excluded(mappings).any(|pattern| {
        let mut parts = pattern.split('/');
        let inside = folder
            .split('/')
            .filter(|name| !name.is_empty())
            .all(|name| parts.next().is_some_and(|part| fits(part, name)));

        inside && parts.next().is_some()
    })
}

/// The mappings of a layout without the folders it leaves out.
fn mapped(mappings: &[(String, String)]) -> impl DoubleEndedIterator<Item = &(String, String)> {
    mappings.iter().filter(|(_, value)| !value.is_empty())
}

pub fn parse_mappings(text: &[u8]) -> Vec<(String, String)> {
    // An old commit with a broken .workspace.toml must not stop the whole history from projecting.
    let parsed = std::str::from_utf8(text)
        .ok()
        .and_then(|text| toml::from_str::<WorkspaceToml>(text).ok());
    let Some(parsed) = parsed else {
        return Vec::new();
    };

    // A folder that is left out is a key that shows nothing. A mapping never has an empty value.
    let left_out = parsed
        .exclude
        .iter()
        .filter_map(|folder| Some((relative(folder)?, String::new())));
    let mut pairs: Vec<(String, String)> = parsed
        .mappings
        .iter()
        .filter_map(|(key, value)| relative(key).zip(from_top(value)))
        .chain(left_out)
        .collect();

    pairs.sort();
    pairs.dedup();

    pairs
}

/// The rest of `path` below `folder`. None if the path is not the folder or inside it.
fn below<'a>(folder: &str, path: &'a str) -> Option<&'a str> {
    let rest = path.strip_prefix(folder)?;

    // The root of the monorepo has the empty path, and everything is below it.
    if rest.is_empty() || folder.is_empty() {
        return Some(rest);
    }

    rest.strip_prefix('/')
}

pub fn join(folder: &str, rest: &str) -> String {
    if rest.is_empty() {
        return folder.to_string();
    }

    if folder.is_empty() {
        return rest.to_string();
    }

    format!("{folder}/{rest}")
}

/// Path in the monorepo of the path `shown` of a workspace. Without a project the whole monorepo
/// is shown.
pub fn mono_path(project: Option<&str>, mappings: &[(String, String)], shown: &str) -> String {
    let Some(project) = project else {
        return shown.to_string();
    };

    // A nested key such as `.workspace/docs` wins over `.workspace`.
    let mapped = mapped(mappings)
        .filter_map(|(key, value)| Some((key.len(), join(value, below(key, shown)?))))
        .max_by_key(|(length, _)| *length);

    match mapped {
        Some((_, path)) => path,
        None => join(project, shown),
    }
}

/// Path in the workspace of a path of the monorepo. None if the workspace does not show it. The
/// root of the workspace is the empty path.
pub fn shown_path(
    project: Option<&str>,
    mappings: &[(String, String)],
    mono: &str,
    is_folder: bool,
) -> Option<String> {
    let Some(project) = project else {
        return Some(mono.to_string());
    };

    let left_out =
        |shown: &str| excluded(mappings).any(|pattern| covers(pattern, shown, is_folder));
    let mapped = mapped(mappings).filter_map(|(key, value)| Some(join(key, below(value, mono)?)));
    let own = below(project, mono)
        .filter(|shown| !left_out(shown))
        .map(str::to_string);

    // A path under a nested key is covered by that key, and then it shows another folder.
    mapped
        .chain(own)
        .find(|shown| mono_path(Some(project), mappings, shown) == mono)
}

/// True if the tree of `commit` has a folder at `path`. This reads the raw objects and keeps
/// nothing, so many threads can run it for the commits of a long history.
pub fn has_folder(
    objects: &impl Find,
    commit: ObjectId,
    path: &str,
    buffer: &mut Vec<u8>,
) -> Result<bool> {
    let mut tree = objects
        .try_find(&commit, buffer)
        .map_err(|error| anyhow!(error))?
        .and_then(|data| data.try_into_commit_iter())
        .with_context(|| format!("cannot read the commit {commit}"))?
        .tree_id()?;

    for part in path.split('/').filter(|part| !part.is_empty()) {
        let entries = objects
            .try_find(&tree, buffer)
            .map_err(|error| anyhow!(error))?
            .and_then(|data| data.try_into_tree_iter())
            .with_context(|| format!("cannot read the tree {tree}"))?;
        let mut folder = None;

        for entry in entries {
            let entry = entry?;

            if entry.filename == part {
                folder = entry.mode.is_tree().then(|| entry.oid.to_owned());

                break;
            }
        }

        let Some(folder) = folder else {
            return Ok(false);
        };

        tree = folder;
    }

    Ok(true)
}

impl Repo {
    /// Checks the .workspace.toml text of a project in `commit`, and that every mapping points at
    /// something committed.
    pub fn check_workspace_toml(&self, commit: ObjectId, text: &[u8]) -> Result<()> {
        let text = std::str::from_utf8(text).context(".workspace.toml is not UTF-8")?;
        let parsed = toml::from_str::<WorkspaceToml>(text).context(".workspace.toml")?;
        let mut errors = Vec::new();

        for (key, value) in &parsed.mappings {
            let Some(value) = from_top(value).filter(|_| relative(key).is_some()) else {
                errors.push(format!(
                    "'{key}' = '{value}': the left side must be a relative path, and neither side may have '..'"
                ));

                continue;
            };

            // A submodule has an entry in the tree and nothing behind it.
            if self
                .entry(commit, &value)?
                .is_none_or(|entry| entry.mode.is_commit())
            {
                errors.push(format!(
                    "'{key}' points at '{value}', which is not committed in the monorepo"
                ));
            }
        }

        for folder in &parsed.exclude {
            if relative(folder).is_none() {
                errors.push(format!(
                    "{SPARSE_EXCLUDE} '{folder}': this must be a relative path or pattern without '..'"
                ));
            }
        }

        if !errors.is_empty() {
            bail!(".workspace.toml:\n  {}", errors.join("\n  "));
        }

        Ok(())
    }

    /// Checks that the monorepo commit `commit` has a project with a usable .workspace.toml at
    /// `path`.
    pub fn check_project(&self, commit: ObjectId, path: &str) -> Result<()> {
        let Some(toml) = self.entry(commit, &join(path, ".workspace.toml"))? else {
            if self.has_project(commit, path)? {
                return Ok(());
            }

            bail!("/{path} has no .workspace.toml in the monorepo");
        };

        self.check_workspace_toml(commit, &self.read_blob(toml.oid)?)
    }

    /// True if this clone shows its project by the checkout's own LOCAL file alone, because the
    /// monorepo has no .workspace.toml for it.
    pub fn local_only(&self) -> bool {
        self.config("ws.local").as_deref() == Some("true")
    }

    /// True if `commit` has the project at `path` for this clone to show. That takes the
    /// project's .workspace.toml, or only its folder in a clone that shows it by its own file.
    pub fn has_project(&self, commit: ObjectId, path: &str) -> Result<bool> {
        if self
            .entry(commit, &join(path, ".workspace.toml"))?
            .is_some()
        {
            return Ok(true);
        }

        let folder = self.entry(commit, path)?;

        Ok(self.local_only() && folder.is_some_and(|folder| folder.mode.is_tree()))
    }

    /// True if the workspace at `path` shows the monorepo commit `mono`. Such a commit has a
    /// stand-in, unless it looks the same in the workspace as in the monorepo.
    pub fn shows(&self, mono: ObjectId, path: &str) -> Result<bool> {
        if self.find_ref(&format!("refs/replace/{mono}"))?.is_some() {
            return Ok(true);
        }

        Ok(self.workspace_tree(mono, path)? == Some(self.tree_of(mono)?))
    }

    /// True if this workspace can show `commit`: it shows it as a commit of the monorepo, or it
    /// was made in the workspace and so has the project's .workspace.toml at its top. A commit of
    /// the monorepo can have a .workspace.toml at its top too, the one of the root. It is told
    /// apart by the file in the folder of the project. shortcut: a workspace of the root, and one
    /// that only the checkout's own file makes, have no file in their commits to tell them by, so
    /// every commit passes. Upgrade by walking back to a commit of the monorepo.
    pub fn can_show(&self, commit: ObjectId) -> Result<bool> {
        let stand_in = self.find_ref(&format!("refs/replace/{commit}"))?;

        if stand_in.is_some() || self.local_only() {
            return Ok(true);
        }

        let project = self.workspace_path().unwrap_or_default();
        let pushed: Vec<ObjectId> = self.refs(MONO)?.into_iter().map(|(_, id)| id).collect();

        // A commit from other history can look the same in the workspace too. One of the monorepo
        // is under a branch of the monorepo, or `git ws switch` noted it with itself as it brought
        // it along.
        let of_the_monorepo = self.ahead(&[commit], &pushed)?.is_empty()
            || read_carried(self)?
                .get(&commit)
                .is_some_and(|was| was.contains(&commit));

        if of_the_monorepo && self.shows(commit, &project)? {
            return Ok(true);
        }

        let has_the_project = !project.is_empty()
            && self
                .entry(commit, &join(&project, ".workspace.toml"))?
                .is_some();

        Ok(!has_the_project && self.entry(commit, ".workspace.toml")?.is_some())
    }

    pub fn read_blob(&self, oid: ObjectId) -> Result<Vec<u8>> {
        if let Some(object) = self.git.try_find_object(oid)? {
            return Ok(object.data.clone());
        }

        // A blob:none clone does not have every file. Git downloads the missing one, which
        // gitoxide cannot do.
        self.output(&["cat-file", "blob", &oid.to_string()], None)
    }

    /// Entries of a tree, or of the tree of a commit. A missing tree is empty.
    fn entries(&self, tree: Option<ObjectId>) -> Result<Vec<gix::objs::tree::Entry>> {
        let Some(tree) = tree else {
            return Ok(Vec::new());
        };

        let tree = self.git.find_object(tree)?.peel_to_tree()?;

        Ok(tree
            .decode()?
            .entries
            .iter()
            .map(|entry| (*entry).into())
            .collect())
    }

    /// The entry at `path` in a tree, or in the tree of a commit.
    pub fn entry(&self, tree: ObjectId, path: &str) -> Result<Option<Entry>> {
        let mut tree = self.git.find_object(tree)?.peel_to_tree()?;

        if path.is_empty() {
            return Ok(Some(Entry::tree(tree.id)));
        }

        let mut parts = path.split('/').peekable();

        while let Some(part) = parts.next() {
            let found = tree
                .decode()?
                .entries
                .iter()
                .find(|entry| entry.filename == part)
                .map(|entry| Entry {
                    mode: entry.mode,
                    oid: entry.oid.to_owned(),
                });

            let Some(found) = found else {
                return Ok(None);
            };

            if parts.peek().is_none() {
                return Ok(Some(found));
            }

            if !found.mode.is_tree() {
                return Ok(None);
            }

            tree = self.git.find_tree(found.oid)?;
        }

        Ok(None)
    }

    /// The folders in `tree` that `pattern` names, where a `*` or a `?` stays inside one name.
    fn matching(&self, tree: Option<ObjectId>, pattern: &str) -> Result<Vec<String>> {
        let (part, rest) = pattern.split_once('/').unwrap_or((pattern, ""));
        let mut found = Vec::new();

        for entry in self.entries(tree)? {
            let name = entry.filename.to_string();

            if !fits(part, &name) || !entry.mode.is_tree() {
                continue;
            }

            if rest.is_empty() {
                found.push(name);
            } else {
                let inside = self.matching(Some(entry.oid), rest)?;

                found.extend(inside.iter().map(|path| format!("{name}/{path}")));
            }
        }

        Ok(found)
    }

    /// Returns `tree` with `path` set to the entry `new`, or removed when `new` is None.
    pub fn graft(
        &self,
        tree: Option<ObjectId>,
        path: &str,
        new: Option<Entry>,
    ) -> Result<Option<ObjectId>> {
        // The empty path is the tree itself, which the root of the monorepo is shown at.
        if path.is_empty() {
            return Ok(new.map(|new| new.oid));
        }

        let mut entries = self.entries(tree)?;
        let (head, rest) = path.split_once('/').unwrap_or((path, ""));
        let at = entries.iter().position(|entry| entry.filename == head);
        let new = if rest.is_empty() {
            new
        } else {
            let old = at
                .map(|at| &entries[at])
                .filter(|old| old.mode.is_tree())
                .map(|old| old.oid);

            self.graft(old, rest, new)?.map(Entry::tree)
        };

        if let Some(at) = at {
            entries.remove(at);
        }

        if let Some(new) = new {
            entries.push(gix::objs::tree::Entry {
                mode: new.mode,
                filename: head.into(),
                oid: new.oid,
            });
        }

        if entries.is_empty() {
            return Ok(None);
        }

        // Git orders the entries of a tree as if the name of a folder ended in a slash.
        entries.sort();

        Ok(Some(
            self.git.write_object(gix::objs::Tree { entries })?.detach(),
        ))
    }

    /// Tree of the workspace layout for the monorepo commit `mono`. None if the project is not in
    /// it.
    pub fn workspace_tree(&self, mono: ObjectId, path: &str) -> Result<Option<ObjectId>> {
        let Some(project) = self
            .entry(mono, path)?
            .filter(|project| project.mode.is_tree())
        else {
            return Ok(None);
        };

        let layout = self.layout();
        let mut sources = Vec::new();

        for (_, value) in mapped(&layout) {
            sources.push(self.entry(mono, value)?);
        }

        let key = (project.oid, sources);

        if let Some(tree) = self.workspaces.borrow().get(&key) {
            return Ok(*tree);
        }

        let mut tree = Some(project.oid);

        // The folders that are left out go first, so that a mapping can still show one of them.
        for pattern in excluded(&layout) {
            for folder in self.matching(tree, pattern)? {
                tree = self.graft(tree, &folder, None)?;
            }
        }

        for ((name, _), source) in mapped(&layout).zip(&key.1) {
            if source.is_some() {
                tree = self.graft(tree, name, *source)?;
            }
        }

        self.workspaces.borrow_mut().insert(key, tree);

        Ok(tree)
    }

    /// Tree of the monorepo commit `mono` with the content of the workspace tree or commit
    /// `workspace` put back.
    pub fn mono_tree(
        &mut self,
        workspace: ObjectId,
        mono: ObjectId,
        path: &str,
    ) -> Result<Option<ObjectId>> {
        if self.entry(mono, path)?.is_none() {
            bail!("/{path} is not in {mono}");
        }

        let layout = self.layout();
        let mut tree = Some(self.tree_of(mono)?);
        let mut workspace = Some(workspace);

        // Nested keys are peeled off first, so `.workspace` goes back without `.workspace/docs`
        // in it.
        for (key, value) in mapped(&layout).rev() {
            let moved = match workspace {
                Some(workspace) => self.entry(workspace, key)?,
                None => None,
            };

            tree = self.graft(tree, value, moved)?;
            workspace = self.graft(workspace, key, None)?;
        }

        // A folder that is left out comes back as the monorepo has it by now, which includes
        // what a mapping of it changed.
        let project = match tree {
            Some(tree) => self.entry(tree, path)?.map(|project| project.oid),
            None => None,
        };

        for pattern in excluded(&layout) {
            if let Some(added) = self.matching(workspace, pattern)?.first() {
                return Err(refusal(anyhow!(
                    "{added} is left out of this workspace, so nothing can be committed there"
                )));
            }

            for folder in self.matching(project, pattern)? {
                let kept = self.entry(tree.unwrap_or(mono), &join(path, &folder))?;

                workspace = self.graft(workspace, &folder, kept)?;
            }
        }

        // Without mappings `workspace` is still what was passed in, which can be a commit.
        let workspace = match workspace {
            Some(workspace) => Some(Entry::tree(self.tree_of(workspace)?)),
            None => None,
        };

        self.graft(tree, path, workspace)
    }

    /// The tree of a commit. A tree is returned as it is.
    pub fn tree_of(&self, id: ObjectId) -> Result<ObjectId> {
        Ok(self.git.find_object(id)?.peel_to_tree()?.id)
    }

    /// Parents of a commit, as the commit itself names them.
    pub fn parents_of(&self, commit: ObjectId) -> Result<Vec<ObjectId>> {
        Ok(self
            .git
            .find_commit(commit)?
            .parent_ids()
            .map(|id| id.detach())
            .collect())
    }

    fn read_commit(&self, commit: ObjectId) -> Result<(Vec<Vec<u8>>, Vec<u8>)> {
        let data = self.git.find_commit(commit)?.detach().data;
        let end = data.windows(2).position(|pair| pair == b"\n\n");
        let head = &data[..end.unwrap_or(data.len())];
        let message = end.map_or(&[][..], |end| &data[end + 2..]);

        Ok((
            head.split(|&byte| byte == b'\n')
                .map(<[u8]>::to_vec)
                .collect(),
            message.to_vec(),
        ))
    }

    /// Copies `commit` onto another tree and parents. Author, committer and message stay byte
    /// for byte.
    pub fn rewrite(
        &self,
        commit: ObjectId,
        tree: ObjectId,
        parents: &[ObjectId],
    ) -> Result<ObjectId> {
        self.rewrite_as(commit, tree, parents, None)
    }

    /// The same, with `message` in place of the one that the commit has.
    pub fn rewrite_as(
        &self,
        commit: ObjectId,
        tree: ObjectId,
        parents: &[ObjectId],
        message: Option<&[u8]>,
    ) -> Result<ObjectId> {
        let (head, own) = self.read_commit(commit)?;
        let mut data = format!("tree {tree}\n").into_bytes();
        let mut dropping = false;

        for parent in parents {
            data.extend_from_slice(format!("parent {parent}\n").as_bytes());
        }

        for line in &head {
            // A line starting with a space continues the header above it, as in a multi-line
            // gpgsig.
            if !line.starts_with(b" ") {
                let name = line.split(|&byte| byte == b' ').next().unwrap_or_default();

                dropping = [&b"tree"[..], b"parent", b"gpgsig", b"gpgsig-sha256"].contains(&name);
            }

            if !dropping {
                data.extend_from_slice(line);
                data.push(b'\n');
            }
        }

        data.push(b'\n');
        data.extend_from_slice(message.unwrap_or(&own));

        Ok(self.git.objects.write_buf(Kind::Commit, &data)?)
    }

    pub fn is_signed(&self, commit: ObjectId) -> Result<bool> {
        Ok(self
            .read_commit(commit)?
            .0
            .iter()
            .any(|line| line.starts_with(b"gpgsig")))
    }

    /// Like rewrite, for a signed commit. The copy is signed with the key of whoever runs the
    /// push.
    pub fn resign(
        &self,
        commit: ObjectId,
        tree: ObjectId,
        parents: &[ObjectId],
    ) -> Result<ObjectId> {
        // A signature only covers the exact commit it was made on, so the one on the commit made
        // in the workspace cannot be carried over. `git commit-tree` does the signing, which keeps
        // gpg.format and user.signingkey in git's hands.
        let (head, message) = self.read_commit(commit)?;
        let short = commit.to_hex_with_len(8);
        let mut command = self.command();

        command.args(["commit-tree", "-S", &tree.to_string()]);

        for parent in parents {
            command.args(["-p", &parent.to_string()]);
        }

        command.args(["-F", "-"]);

        for line in &head {
            let role = if line.starts_with(b"author ") {
                "AUTHOR"
            } else if line.starts_with(b"committer ") {
                "COMMITTER"
            } else {
                continue;
            };

            let unreadable = || format!("cannot read the {} of {short}", role.to_lowercase());
            let mut fields = line[role.len() + 1..].rsplitn(3, |&byte| byte == b' ');
            let zone = fields.next().with_context(unreadable)?;
            let seconds = fields.next().with_context(unreadable)?;
            let who = fields.next().with_context(unreadable)?;
            let split = who.windows(2).rposition(|pair| pair == b" <");
            let name = split.map_or(&[][..], |at| &who[..at]);
            let email = split.map_or(who, |at| &who[at + 2..]);
            let email = email.strip_suffix(b">").unwrap_or(email);
            let date = [b"@", seconds, b" ", zone].concat();

            command.env(format!("GIT_{role}_NAME"), OsStr::from_bytes(name));
            command.env(format!("GIT_{role}_EMAIL"), OsStr::from_bytes(email));
            command.env(format!("GIT_{role}_DATE"), OsStr::from_bytes(&date));
        }

        let output = capture(command, Some(&message))?;

        if !output.status.success() {
            let errors = String::from_utf8_lossy(&output.stderr);

            bail!("could not sign the monorepo commit for {short}:\n{errors}");
        }

        parse_id(&text(output.stdout)?)
    }
}
