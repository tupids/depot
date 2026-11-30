//! The top level of `Cargo.nix`.

use std::collections::{BTreeMap, HashMap, HashSet};

use cargo_metadata::{Metadata, Node, Package, PackageId};
use cargo_util_schemas::manifest::TomlManifest;
use minijinja::Environment;
use minijinja::syntax::SyntaxConfig;
use minijinja::value::{Serde, Value};

use crate::Result;
use crate::emit;
use crate::manifest::{self, Checksums};
use crate::package::Context;
use crate::settings::IncludeMetadata;

pub(crate) fn generate(
    metadata: &Metadata,
    checksums: &Checksums,
    root_manifest: &TomlManifest,
    include_metadata: &IncludeMetadata,
    git: &crate::git::Locks,
) -> Result<String> {
    let resolver = manifest::resolver(root_manifest);
    let profiles = manifest::profiles(root_manifest)?;
    let keys = package_keys(&metadata.packages);
    let members: HashSet<&PackageId> = metadata.workspace_members.iter().collect();
    // A misspelled package would otherwise go without its metadata in silence.
    let known = |name: &str| {
        metadata
            .packages
            .iter()
            .any(|package| package.name.as_str() == name || keys[&package.id] == name)
    };

    if let Some(name) = include_metadata.unknown(known) {
        return Err(format!("`include-metadata` names `{name}`, which is no package in Cargo.lock. Name a package, or `name-version` for one version.").into());
    }

    let by_id: HashMap<&PackageId, &Package> = metadata
        .packages
        .iter()
        .map(|package| (&package.id, package))
        .collect();
    let resolve = metadata
        .resolve
        .as_ref()
        .ok_or("cargo metadata returned no resolve section")?;
    let nodes: HashMap<&PackageId, &Node> =
        resolve.nodes.iter().map(|node| (&node.id, node)).collect();
    let context = Context {
        root: metadata.workspace_root.as_std_path(),
        root_manifest,
        keys: &keys,
        members: &members,
        by_id: &by_id,
        nodes: &nodes,
        checksums,
        include_metadata,
        git,
    };

    let mut packages = BTreeMap::new();
    let mut member_keys = BTreeMap::new();

    for package in &metadata.packages {
        let key = keys[&package.id].clone();

        if members.contains(&package.id) {
            member_keys.insert(package.name.to_string(), key.clone());
        }

        packages.insert(key, context.package(package)?);
    }

    // What a plain `cargo build` at the root selects. Left out when it is
    // every member, and when cargo is too old to report it.
    let mut default_members: Vec<String> = if metadata.workspace_default_members.is_available() {
        metadata
            .workspace_default_members
            .iter()
            .map(|id| by_id[id].name.to_string())
            .collect()
    } else {
        Vec::new()
    };

    default_members.sort();

    let default_members = (!default_members.is_empty()
        && default_members.len() != member_keys.len())
    .then_some(default_members);

    Ok(templates()?
        .get_template("Cargo.nix")?
        .render(minijinja::context! {
            resolver,
            profiles => profiles.map(|profiles| Value::from(Serde(profiles))),
            members => member_keys,
            default_members,
            packages => Value::from(Serde(packages)),
        })?)
}

fn templates() -> Result<Environment<'static>> {
    let mut environment = Environment::new();

    environment.set_syntax(
        SyntaxConfig::builder()
            .trim_blocks(true)
            .lstrip_blocks(true)
            .build()?,
    );
    environment.add_filter("nix", |value: Value| emit::nix(&value));
    environment.add_filter("name", |name: String| emit::attr_name(&name));
    environment.add_template("Cargo.nix", include_str!("templates/Cargo.nix.jinja"))?;

    Ok(environment)
}

/// Keys are `name-version`. Packages that share both get a suffix from their
/// package id, so keys stay unique and stable.
fn package_keys(packages: &[Package]) -> HashMap<PackageId, String> {
    let mut counts: HashMap<String, usize> = HashMap::new();

    for package in packages {
        *counts.entry(plain_key(package)).or_default() += 1;
    }

    packages
        .iter()
        .map(|package| {
            let plain = plain_key(package);
            let key = if counts[&plain] > 1 {
                format!("{plain}-{:08x}", fnv1a(&package.id.repr) as u32)
            } else {
                plain
            };

            (package.id.clone(), key)
        })
        .collect()
}

fn plain_key(package: &Package) -> String {
    format!("{}-{}", package.name, package.version)
}

/// `std`'s hasher is not stable between Rust releases, and these values are
/// written into a checked-in file.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::generate;
    use crate::manifest::Checksums;

    // The Nix side fetches registry packages from crates.io only, so the
    // generator refuses a package from another registry and names it.
    #[test]
    fn another_registry_is_refused() {
        let metadata = serde_json::json!({
            "version": 1,
            "workspace_root": "/workspace",
            "target_directory": "/workspace/target",
            "workspace_members": [],
            "resolve": { "nodes": [], "root": null },
            "packages": [{
                "name": "private",
                "version": "1.0.0",
                "id": "registry+https://example.com/index#private@1.0.0",
                "source": "registry+https://example.com/index",
                "dependencies": [],
                "targets": [],
                "features": {},
                "manifest_path": "/registry/private-1.0.0/Cargo.toml",
            }],
        });

        let metadata = cargo_metadata::MetadataCommand::parse(metadata.to_string()).unwrap();
        let error = generate(
            &metadata,
            &Checksums::default(),
            &cargo_util_schemas::manifest::TomlManifest::default(),
            &crate::settings::IncludeMetadata::None,
            &crate::git::Locks::default(),
        )
        .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("private 1.0.0 comes from registry+https://example.com/index")
        );
    }
}
