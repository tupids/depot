//! Translating trees and commits between the layout of the monorepo and the layout of a view.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;

use anyhow::{Context, Result, anyhow, bail};
use gix::ObjectId;
use gix::objs::tree::{EntryKind, EntryMode};
use gix::objs::{Find, Kind, Write};
use serde::Deserialize;

use crate::repo::{Repo, capture, parse_id, text};

/// (key, value) pairs of a view.toml, parent keys before the keys nested inside them.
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

/// The view.toml of a project. A key is a path in the view, and its value is the path in the
/// monorepo that is shown there.
#[derive(Deserialize)]
struct ViewToml {
    #[serde(default)]
    mappings: BTreeMap<String, String>,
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

pub fn parse_mappings(text: &[u8]) -> Vec<(String, String)> {
    // An old commit with a broken view.toml must not stop the whole history from projecting.
    let parsed = std::str::from_utf8(text)
        .ok()
        .and_then(|text| toml::from_str::<ViewToml>(text).ok());
    let mappings = parsed.map(|parsed| parsed.mappings).unwrap_or_default();
    let mut pairs: Vec<(String, String)> = mappings
        .iter()
        .filter_map(|(key, value)| relative(key).zip(relative(value)))
        .collect();

    pairs.sort();

    pairs
}

/// The rest of `path` below `folder`. None if the path is not the folder or inside it.
fn below<'a>(folder: &str, path: &'a str) -> Option<&'a str> {
    let rest = path.strip_prefix(folder)?;

    if rest.is_empty() {
        return Some(rest);
    }

    rest.strip_prefix('/')
}

fn join(folder: &str, rest: &str) -> String {
    if rest.is_empty() {
        return folder.to_string();
    }

    format!("{folder}/{rest}")
}

/// Path in the monorepo of the path `shown` of a view. Without a project the whole monorepo
/// is shown.
pub fn mono_path(project: Option<&str>, mappings: &[(String, String)], shown: &str) -> String {
    let Some(project) = project else {
        return shown.to_string();
    };

    // A nested key such as `.workspace/docs` wins over `.workspace`.
    let mapped = mappings
        .iter()
        .filter_map(|(key, value)| Some((key.len(), join(value, below(key, shown)?))))
        .max_by_key(|(length, _)| *length);

    match mapped {
        Some((_, path)) => path,
        None => join(project, shown),
    }
}

/// Path in the view of a path of the monorepo. None if the view does not show it. The root of
/// the view is the empty path.
pub fn shown_path(
    project: Option<&str>,
    mappings: &[(String, String)],
    mono: &str,
) -> Option<String> {
    let Some(project) = project else {
        return Some(mono.to_string());
    };

    let mapped = mappings
        .iter()
        .filter_map(|(key, value)| Some(join(key, below(value, mono)?)));
    let own = below(project, mono).map(str::to_string);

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

    for part in path.split('/') {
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
    /// Checks the view.toml text of a project in `commit`, and that every mapping points at
    /// something committed.
    pub fn check_view_toml(&self, commit: ObjectId, text: &[u8]) -> Result<()> {
        let text = std::str::from_utf8(text).context("view.toml is not UTF-8")?;
        let parsed = toml::from_str::<ViewToml>(text).context("view.toml")?;
        let mut errors = Vec::new();

        for (key, value) in &parsed.mappings {
            let Some(value) = relative(value).filter(|_| relative(key).is_some()) else {
                errors.push(format!(
                    "'{key}' = '{value}': both sides must be relative paths without '..'"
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

        if !errors.is_empty() {
            bail!("view.toml:\n  {}", errors.join("\n  "));
        }

        Ok(())
    }

    /// Checks that the monorepo commit `commit` has a project with a usable view.toml at `path`.
    pub fn check_project(&self, commit: ObjectId, path: &str) -> Result<()> {
        let toml = self
            .entry(commit, &format!("{path}/view.toml"))?
            .with_context(|| format!("{path} has no view.toml in the monorepo"))?;

        self.check_view_toml(commit, &self.read_blob(toml.oid)?)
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

    /// Returns `tree` with `path` set to the entry `new`, or removed when `new` is None.
    pub fn graft(
        &self,
        tree: Option<ObjectId>,
        path: &str,
        new: Option<Entry>,
    ) -> Result<Option<ObjectId>> {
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

    /// Tree of the view layout for the monorepo commit `mono`. None if the project is not in it.
    pub fn view_tree(&mut self, mono: ObjectId, path: &str) -> Result<Option<ObjectId>> {
        let Some(project) = self
            .entry(mono, path)?
            .filter(|project| project.mode.is_tree())
        else {
            return Ok(None);
        };

        let mappings = self.layout();
        let mut sources = Vec::new();

        for (_, value) in mappings.iter() {
            sources.push(self.entry(mono, value)?);
        }

        let key = (project.oid, sources);

        if let Some(tree) = self.views.get(&key) {
            return Ok(*tree);
        }

        let mut tree = Some(project.oid);

        for ((name, _), source) in mappings.iter().zip(&key.1) {
            if source.is_some() {
                tree = self.graft(tree, name, *source)?;
            }
        }

        self.views.insert(key, tree);

        Ok(tree)
    }

    /// Tree of the monorepo commit `mono` with the content of the view tree or commit `view`
    /// put back.
    pub fn mono_tree(
        &mut self,
        view: ObjectId,
        mono: ObjectId,
        path: &str,
    ) -> Result<Option<ObjectId>> {
        if self.entry(mono, path)?.is_none() {
            bail!("{path} is not in {mono}");
        }

        let mappings = self.layout();
        let mut tree = Some(self.tree_of(mono)?);
        let mut view = Some(view);

        // Nested keys are peeled off first, so `.workspace` goes back without `.workspace/docs`
        // in it.
        for (key, value) in mappings.iter().rev() {
            let moved = match view {
                Some(view) => self.entry(view, key)?,
                None => None,
            };

            tree = self.graft(tree, value, moved)?;
            view = self.graft(view, key, None)?;
        }

        // Without mappings `view` is still what was passed in, which can be a commit.
        let view = match view {
            Some(view) => Some(Entry::tree(self.tree_of(view)?)),
            None => None,
        };

        self.graft(tree, path, view)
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
        let (head, message) = self.read_commit(commit)?;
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
        data.extend_from_slice(&message);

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
        // in the view cannot be carried over. `git commit-tree` does the signing, which keeps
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
