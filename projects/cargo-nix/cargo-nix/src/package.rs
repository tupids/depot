//! One package of `Cargo.nix`: its source, targets and dependencies.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use cargo_metadata::{Dependency, DependencyKind, Node, Package, PackageId, Target, TargetKind};
use serde_json::{Value, json};

use crate::Result;
use crate::emit;
use crate::manifest::{self, Checksums, SwitchedOff};
use crate::paths::relative;
use crate::settings::IncludeMetadata;

const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

pub(crate) struct Context<'a> {
    pub(crate) root: &'a Path,
    pub(crate) root_manifest: &'a cargo_util_schemas::manifest::TomlManifest,
    pub(crate) keys: &'a HashMap<PackageId, String>,
    pub(crate) members: &'a HashSet<&'a PackageId>,
    pub(crate) by_id: &'a HashMap<&'a PackageId, &'a Package>,
    pub(crate) nodes: &'a HashMap<&'a PackageId, &'a Node>,
    pub(crate) checksums: &'a Checksums,
    pub(crate) include_metadata: &'a IncludeMetadata,
    pub(crate) git: &'a crate::git::Locks,
}

impl Context<'_> {
    pub(crate) fn package(&self, package: &Package) -> Result<Value> {
        let is_member = self.members.contains(&package.id);
        let manifest_dir = package
            .manifest_path
            .parent()
            .ok_or("manifest path has no parent")?
            .as_std_path();
        // A member's manifest says what cargo metadata does not report: target
        // flags set to false, and its lints. Others need neither.
        let member_manifest = if is_member {
            Some(manifest::read(package.manifest_path.as_std_path())?)
        } else {
            None
        };

        let switched_off = member_manifest
            .as_ref()
            .map(manifest::switched_off)
            .unwrap_or_default();
        let targets: Vec<Value> = package
            .targets
            .iter()
            .filter(|target| is_member || matches!(kind(target), "lib" | "custom-build"))
            .map(|target| target_entry(target, manifest_dir, &switched_off))
            .collect();
        let dependencies: Vec<Value> = package
            .dependencies
            .iter()
            .filter(|dependency| is_member || dependency.kind != DependencyKind::Development)
            .map(|dependency| self.dependency(package, dependency))
            .collect();
        let metadata = (self.include_metadata.includes(
            package.name.as_str(),
            &self.keys[&package.id],
            is_member,
        ) && !package.metadata.is_null())
        .then_some(&package.metadata);
        let lints = member_manifest
            .as_ref()
            .map(|member_manifest| manifest::lints(member_manifest, self.root_manifest));

        Ok(json!({
            "member": is_member,
            "name": package.name.as_str(),
            "version": package.version.to_string(),
            "source": self.source(package, manifest_dir)?,
            "edition": package.edition.as_str(),
            "links": package.links,
            "authors": package.authors.join(":"),
            "description": package.description,
            "homepage": package.homepage,
            "repository": package.repository,
            "license": package.license,
            "license_file": package.license_file,
            "rust_version": package.rust_version.as_ref().map(ToString::to_string),
            "readme": package.readme,
            // `cargo run` starts this binary when the package has several.
            // Only members are run, so a dependency's is left out.
            "default_run": package.default_run.as_ref().filter(|_| is_member),
            "targets": targets,
            "features": package.features,
            "dependencies": dependencies,
            "metadata": metadata,
            "lints": lints,
        }))
    }

    fn source(&self, package: &Package, manifest_dir: &Path) -> Result<Value> {
        let Some(source) = &package.source else {
            return Ok(json!({ "type": "path", "path": relative(self.root, manifest_dir) }));
        };

        if let Some(repository) = crate::git::repository(&source.repr) {
            let repository = repository?;
            let key = format!("{}-{}", package.name, package.version);
            let directory = self.git.directory(&repository, &key, manifest_dir)?;

            return Ok(json!({
                "type": "git",
                "url": repository.0,
                "rev": repository.1,
                "narHash": self.git.hash(&repository)?,
                "subdir": directory,
            }));
        }

        if source.repr != CRATES_IO {
            return Err(format!(
                "{} {} comes from {}, and only crates.io, git and path sources are supported",
                package.name, package.version, source.repr
            )
            .into());
        }

        let key = (
            package.name.to_string(),
            package.version.to_string(),
            source.repr.clone(),
        );
        let checksum = self.checksums.get(&key).ok_or_else(|| {
            format!(
                "Cargo.lock has no checksum for {} {}",
                package.name, package.version
            )
        })?;

        Ok(json!({ "type": "crates-io", "sha256": checksum }))
    }

    fn dependency(&self, package: &Package, dependency: &Dependency) -> Value {
        let kind = match dependency.kind {
            DependencyKind::Build => Some("build"),
            DependencyKind::Development => Some("dev"),
            _ => None,
        };

        json!({
            "name": dependency.name,
            "rename": dependency.rename,
            // A dependency no feature can reach is absent from the lockfile
            // and has no package. The Nix resolver reports it if one
            // activates it.
            "package": self.locked_package(package, dependency),
            "kind": kind,
            "optional": dependency.optional,
            "uses_default_features": dependency.uses_default_features,
            "features": dependency.features,
            "target": dependency.target.as_ref().map(emit::platform_predicate),
        })
    }

    /// The locked package a declared dependency resolved to, from the edges
    /// in cargo's resolve section.
    fn locked_package(&self, package: &Package, dependency: &Dependency) -> Option<&str> {
        let node = self.nodes.get(&package.id)?;
        let target = dependency.target.as_ref().map(ToString::to_string);
        let mut candidates: Vec<&Package> = node
            .deps
            .iter()
            .filter(|edge| {
                edge.dep_kinds.iter().any(|info| {
                    info.kind == dependency.kind
                        && info.target.as_ref().map(ToString::to_string) == target
                })
            })
            .filter_map(|edge| self.by_id.get(&edge.pkg).copied())
            .filter(|candidate| {
                candidate.name.as_str() == dependency.name
                    && admits(&dependency.req, &candidate.version)
            })
            .collect();

        if candidates.len() > 1 {
            let same_source: Vec<&Package> = candidates
                .iter()
                .copied()
                .filter(|candidate| {
                    let locked = candidate.source.as_ref().map(|source| source.repr.as_str());
                    let declared = dependency
                        .source
                        .as_ref()
                        .map(|source| source.repr.as_str());

                    locked.map(without_commit) == declared.map(without_commit)
                })
                .collect();

            if !same_source.is_empty() {
                candidates = same_source;
            }
        }

        candidates
            .first()
            .map(|candidate| self.keys[&candidate.id].as_str())
    }
}

/// Collapses cargo's kind list to one value. A library's list repeats its
/// crate types, which `crate_types` already carries.
fn kind(target: &Target) -> &'static str {
    match target.kind.first() {
        Some(TargetKind::Bin) => "bin",
        Some(TargetKind::Test) => "test",
        Some(TargetKind::Bench) => "bench",
        Some(TargetKind::Example) => "example",
        Some(TargetKind::CustomBuild) => "custom-build",
        _ => "lib",
    }
}

fn target_entry(target: &Target, manifest_dir: &Path, switched_off: &SwitchedOff) -> Value {
    let kind = kind(target);
    let is_on = |flag| !switched_off.contains(&(flag, kind.to_string(), target.name.clone()));

    // The template writes the flags after `edition` for members only.
    json!({
        "name": target.name,
        "kind": kind,
        "crate_types": target.crate_types.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "src_path": relative(manifest_dir, target.src_path.as_std_path()),
        "edition": target.edition.as_str(),
        "required_features": target.required_features,
        "doctest": target.doctest,
        "test": target.test,
        "doc": target.doc,
        "harness": is_on("harness"),
        // Cargo benchmarks these three kinds unless told not to.
        "bench": matches!(kind, "lib" | "bin" | "bench") && is_on("bench"),
    })
}

/// A source without the `#commit` a locked git source ends in. A declared
/// one names only the branch, tag or rev it asked for.
fn without_commit(source: &str) -> &str {
    source
        .split_once('#')
        .map_or(source, |(declared, _)| declared)
}

/// A dependency without a version requirement, such as a git or path one,
/// takes any version, pre-releases included. Semver's `*` leaves those out,
/// and cargo does not apply it here.
fn admits(
    requirement: &cargo_metadata::semver::VersionReq,
    version: &cargo_metadata::semver::Version,
) -> bool {
    requirement.comparators.is_empty() || requirement.matches(version)
}

#[cfg(test)]
mod tests {
    use super::admits;

    #[test]
    fn a_locked_git_source_matches_its_branch() {
        let main = "git+https://github.com/oxidecomputer/tufaceous?branch=main";

        assert_eq!(super::without_commit(&format!("{main}#f3b8f10")), main);
        assert_ne!(
            super::without_commit(
                "git+https://github.com/oxidecomputer/tufaceous?branch=v1#9f041f6"
            ),
            main
        );
        assert_eq!(super::without_commit(main), main);
    }

    #[test]
    fn no_requirement_admits_a_pre_release() {
        let any = cargo_metadata::semver::VersionReq::STAR;
        let alpha = cargo_metadata::semver::Version::parse("0.13.0-alpha").unwrap();

        assert!(admits(&any, &alpha));
        assert!(!admits(&"^0.12".parse().unwrap(), &alpha));
        assert!(admits(&"=0.13.0-alpha".parse().unwrap(), &alpha));
    }
}
