//! Locks for git sources: the NAR hash of each repository at its revision,
//! and the directory each package is in. With both, Nix computes a
//! checkout's store path without running git, and finds the package without
//! reading the repository's manifests.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use crate::Result;

/// A repository at one revision.
pub(crate) type Repository = (String, String);

#[derive(Default)]
pub(crate) struct Locks {
    hashes: HashMap<Repository, String>,
    // Given with `--git-locks`, where cargo saw only a vendored copy: each
    // package's directory, keyed by repository and `name-version`.
    directories: HashMap<(Repository, String), String>,
}

impl Locks {
    pub(crate) fn hash(&self, repository: &Repository) -> Result<&str> {
        self.hashes
            .get(repository)
            .map(String::as_str)
            .ok_or_else(|| format!("no narHash for {} at {}", repository.0, repository.1).into())
    }

    /// A package's directory in its repository: from cargo's own checkout, or
    /// as `--git-locks` gave it.
    pub(crate) fn directory(
        &self,
        repository: &Repository,
        package: &str,
        manifest_dir: &Path,
    ) -> Result<String> {
        if let Some(directory) = directory_in_checkout(manifest_dir) {
            return Ok(directory);
        }

        self.directories
            .get(&(repository.clone(), package.to_string()))
            .cloned()
            .ok_or_else(|| {
                format!(
                    "no directory for {package} in {} at {}",
                    repository.0, repository.1
                )
                .into()
            })
    }

    /// Hashes each repository from cargo's own checkout of it: the files git
    /// tracks at the commit, submodules included, copied out and hashed with
    /// `nix-hash`. That is the tree `pkgs.fetchgit` fetches, so the hash is the
    /// one the build's fetch checks, and nothing is fetched again.
    pub(crate) fn hash_checkouts(
        &mut self,
        repositories: &[(Repository, Option<PathBuf>)],
    ) -> Result<()> {
        for (index, (repository, checkout)) in repositories.iter().enumerate() {
            let (url, rev) = repository;
            let checkout = checkout
                .as_ref()
                .ok_or_else(|| format!("cargo has no checkout of {url} at {rev} to hash"))?;
            let copy =
                std::env::temp_dir().join(format!("cargo-nix-hash-{}-{index}", std::process::id()));

            std::fs::create_dir_all(&copy)?;

            let hash = copy_tracked(checkout, &copy).and_then(|()| nar_hash(&copy));
            let removed = std::fs::remove_dir_all(&copy);

            // A failed hash explains more than a failed cleanup after it.
            self.hashes.insert(repository.clone(), hash?);
            removed?;
        }

        Ok(())
    }
}

/// Copies the files git tracks in `checkout`, submodules included, into
/// `copy`, with tar so modes and symlinks are kept.
fn copy_tracked(checkout: &Path, copy: &Path) -> Result<()> {
    let files = std::process::Command::new("git")
        .arg("-C")
        .arg(checkout)
        .args(["ls-files", "-z", "--recurse-submodules"])
        .output()
        .map_err(|error| format!("hashing git sources needs git on PATH: {error}"))?;

    if !files.status.success() {
        return Err(format!(
            "git ls-files failed in {}:\n{}",
            checkout.display(),
            String::from_utf8_lossy(&files.stderr).trim()
        )
        .into());
    }

    let mut create = std::process::Command::new("tar")
        .arg("-C")
        .arg(checkout)
        .args(["--null", "-T", "-", "-cf", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("hashing git sources needs tar on PATH: {error}"))?;
    let archive = create.stdout.take().ok_or("tar has no stdout")?;
    let mut extract = std::process::Command::new("tar")
        .arg("-C")
        .arg(copy)
        .args(["-xf", "-"])
        .stdin(archive)
        .spawn()?;
    let mut list = create.stdin.take().ok_or("tar has no stdin")?;

    list.write_all(&files.stdout)?;
    drop(list);

    let created = create.wait()?;
    let extracted = extract.wait()?;

    if !created.success() || !extracted.success() {
        return Err(format!("copying the files of {} failed", checkout.display()).into());
    }

    Ok(())
}

/// The SRI NAR hash of a directory, as Nix records a fetched tree's.
fn nar_hash(directory: &Path) -> Result<String> {
    let output = std::process::Command::new("nix-hash")
        .args(["--type", "sha256", "--sri"])
        .arg(directory)
        .output()
        .map_err(|error| format!("hashing git sources needs nix-hash on PATH: {error}"))?;

    if !output.status.success() {
        return Err(format!(
            "nix-hash failed:\n{}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }

    Ok(String::from_utf8(output.stdout)?.trim().to_string())
}

/// The repository and revision of a git source, as `cargo metadata` reports
/// it: `git+<url>?<query>#<commit>`.
pub(crate) fn repository(source: &str) -> Option<Result<Repository>> {
    let git = source.strip_prefix("git+")?;
    let Some((url, rev)) = git.rsplit_once('#') else {
        return Some(Err(
            format!("git source without a revision: {source}").into()
        ));
    };

    let url = url.split('?').next().unwrap_or(url);

    Some(Ok((url.to_string(), rev.to_string())))
}

/// A package's directory within its repository, from where cargo checked it
/// out: `<CARGO_HOME>/git/checkouts/<repository>/<revision>/<directory>`. A
/// vendored copy has no repository around it, so it gives none.
pub(crate) fn directory_in_checkout(manifest_dir: &Path) -> Option<String> {
    let components: Vec<Component> = manifest_dir.components().collect();
    let inside = components.get(checkout_depth(&components)?..)?;
    let directory: Vec<&str> = inside
        .iter()
        .map(|component| component.as_os_str().to_str())
        .collect::<Option<_>>()?;

    if directory.is_empty() {
        return Some(".".to_string());
    }

    Some(directory.join("/"))
}

/// The root of cargo's checkout that holds a package's directory,
/// `<CARGO_HOME>/git/checkouts/<repository>/<revision>`.
pub(crate) fn checkout_root(manifest_dir: &Path) -> Option<PathBuf> {
    let components: Vec<Component> = manifest_dir.components().collect();

    Some(
        components
            .get(..checkout_depth(&components)?)?
            .iter()
            .collect(),
    )
}

/// How many components a path inside cargo's checkouts has up to its
/// revision's directory: `<CARGO_HOME>/git/checkouts/<repository>/<revision>`.
fn checkout_depth(components: &[Component]) -> Option<usize> {
    let checkouts = components
        .windows(2)
        .position(|pair| pair[0].as_os_str() == "git" && pair[1].as_os_str() == "checkouts")?;
    let depth = checkouts + 4;

    (components.len() >= depth).then_some(depth)
}

/// Locks given as JSON: a list of `{ url, rev, narHash, locations }`, one for
/// each repository, where `locations` is a JSON file from `name-version` to
/// `{ subdir }`. `cargoNixCheck` and `generateCargoNix` write it from the
/// repositories they vendor, since the generator runs where it cannot fetch.
pub(crate) fn from_json(file: &Path) -> Result<Locks> {
    let mut locks = Locks::default();
    let entries: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(file)?)?;

    for entry in entries {
        let url = entry["url"].as_str().ok_or("a git lock has no url")?;
        let rev = entry["rev"].as_str().ok_or("a git lock has no rev")?;
        let hash = entry["narHash"]
            .as_str()
            .ok_or("a git lock has no narHash")?;
        let locations = entry["locations"]
            .as_str()
            .ok_or("a git lock has no locations")?;
        let repository = (url.to_string(), rev.to_string());
        let packages: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(locations)?)?;

        locks.hashes.insert(repository.clone(), hash.to_string());

        for (package, location) in packages {
            let directory = location["subdir"]
                .as_str()
                .ok_or("a git location has no subdir")?;

            locks
                .directories
                .insert((repository.clone(), package), directory.to_string());
        }
    }

    Ok(locks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_directory_in_a_cargo_checkout() {
        let nested = Path::new("/home/me/.cargo/git/checkouts/omicron-3f2a/0e39fae/oximeter/db");
        let root = Path::new("/home/me/.cargo/git/checkouts/omicron-3f2a/0e39fae");

        assert_eq!(
            directory_in_checkout(nested).as_deref(),
            Some("oximeter/db")
        );
        assert_eq!(directory_in_checkout(root).as_deref(), Some("."));
        assert_eq!(checkout_root(nested).as_deref(), Some(root));
    }

    #[test]
    fn a_vendored_copy_has_no_directory() {
        let vendored = Path::new("/build/cargo-vendor-dir/oximeter-db-0.1.0");

        assert_eq!(directory_in_checkout(vendored), None);
    }

    #[test]
    fn reads_the_repository_of_a_git_source() {
        let source = "git+https://github.com/oxidecomputer/omicron?branch=main#0e39fae";

        assert_eq!(
            repository(source).unwrap().unwrap(),
            (
                "https://github.com/oxidecomputer/omicron".to_string(),
                "0e39fae".to_string()
            )
        );
        assert!(repository("registry+https://github.com/rust-lang/crates.io-index").is_none());
    }
}
