//! Facts from `Cargo.toml` and `Cargo.lock` that `cargo metadata` does not
//! report, read with cargo's own schema types.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use cargo_util_schemas::lockfile::TomlLockfile;
use cargo_util_schemas::manifest::{
    InheritableField, TomlLint, TomlLintLevel, TomlLints, TomlManifest, TomlTarget,
};

use crate::Result;

/// Checksums of registry packages, keyed by name, version and source.
pub(crate) type Checksums = HashMap<(String, String, String), String>;

pub(crate) fn read_checksums(lock_path: &Path) -> Result<Checksums> {
    let text = std::fs::read_to_string(lock_path)
        .map_err(|error| format!("cannot read {}: {error}", lock_path.display()))?;
    let lock: TomlLockfile = toml::from_str(&text)?;

    // Only registry packages carry a checksum.
    Ok(lock
        .package
        .unwrap_or_default()
        .into_iter()
        .filter_map(|package| {
            let checksum = package.checksum?;
            let source = package.source.map(|source| source.source_str().clone());

            Some((
                (package.name, package.version, source.unwrap_or_default()),
                checksum,
            ))
        })
        .collect())
}

/// A manifest, parsed once and handed to the readers below.
pub(crate) fn read(manifest_path: &Path) -> Result<TomlManifest> {
    let text = std::fs::read_to_string(manifest_path)
        .map_err(|error| format!("cannot read {}: {error}", manifest_path.display()))?;

    Ok(toml::from_str(&text)?)
}

/// The resolver version of a root manifest. Without the key, cargo picks it
/// from the root package's edition, and a workspace with no root package
/// gets version 1.
pub(crate) fn resolver(manifest: &TomlManifest) -> &str {
    let workspace = manifest.workspace.as_ref();
    let package = manifest.package.as_deref();
    let explicit = workspace
        .and_then(|workspace| workspace.resolver.as_deref())
        .or_else(|| package.and_then(|package| package.resolver.as_deref()));

    if let Some(resolver) = explicit {
        return resolver;
    }

    // `edition.workspace = true` takes the value from the workspace table.
    let edition = match package.and_then(|package| package.edition.as_ref()) {
        Some(InheritableField::Value(edition)) => Some(edition.as_str()),
        Some(InheritableField::Inherit(_)) => workspace
            .and_then(|workspace| workspace.package.as_ref())
            .and_then(|package| package.edition.as_deref()),
        None => None,
    };

    match edition {
        Some("2024") => "3",
        Some("2021") => "2",
        _ => "1",
    }
}

/// The `[profile]` tables. Cargo reads them from the root manifest only.
pub(crate) fn profiles(manifest: &TomlManifest) -> Result<Option<toml::Value>> {
    let Some(profiles) = &manifest.profile else {
        return Ok(None);
    };

    Ok(Some(toml::Value::try_from(profiles)?))
}

/// Target flags that `cargo metadata` does not report.
pub(crate) const UNREPORTED_FLAGS: [&str; 2] = ["harness", "bench"];

/// Targets that set one of those flags to false, as (flag, kind, name).
pub(crate) type SwitchedOff = HashSet<(&'static str, String, String)>;

pub(crate) fn switched_off(manifest: &TomlManifest) -> SwitchedOff {
    let flag = |target: &TomlTarget, flag: &str| match flag {
        "harness" => target.harness,
        _ => target.bench,
    };

    let mut off = SwitchedOff::new();
    let mut note = |kind: &str, name: &str, target: &TomlTarget| {
        for name_of_flag in UNREPORTED_FLAGS {
            if flag(target, name_of_flag) == Some(false) {
                off.insert((name_of_flag, kind.to_string(), name.to_string()));
            }
        }
    };

    let kinds = [
        ("bin", &manifest.bin),
        ("test", &manifest.test),
        ("bench", &manifest.bench),
        ("example", &manifest.example),
    ];

    for (kind, targets) in kinds {
        for target in targets.iter().flatten() {
            if let Some(name) = &target.name {
                note(kind, name, target);
            }
        }
    }

    if let Some(lib) = &manifest.lib {
        // A lib without a name of its own is named after the package.
        let package_name = manifest
            .package
            .as_ref()
            .and_then(|package| package.name.as_ref())
            .map(|name| name.replace('-', "_"));

        if let Some(name) = lib.name.clone().or(package_name) {
            note("lib", &name, lib);
        }
    }

    off
}

/// The rustc flags for a member's `[lints]` table, built as cargo builds
/// them.
pub(crate) fn lints(manifest: &TomlManifest, root_manifest: &TomlManifest) -> Vec<String> {
    let Some(lints) = &manifest.lints else {
        return Vec::new();
    };

    if lints.workspace {
        let inherited = root_manifest
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.lints.as_ref());

        return inherited.map(lint_flags).unwrap_or_default();
    }

    lint_flags(&lints.lints)
}

fn lint_flags(lints: &TomlLints) -> Vec<String> {
    let mut flags = Vec::new();
    let mut check_cfg = Vec::new();

    for tool in ["rust", "clippy"] {
        for (name, lint) in lints.get(tool).into_iter().flatten() {
            let flag = match lint.level() {
                TomlLintLevel::Forbid => "--forbid",
                TomlLintLevel::Deny => "--deny",
                TomlLintLevel::Warn => "--warn",
                TomlLintLevel::Allow => "--allow",
            };

            let lint_name = if tool == "rust" {
                name.clone()
            } else {
                format!("{tool}::{name}")
            };

            flags.push((
                lint.priority(),
                std::cmp::Reverse(name.clone()),
                format!("{flag}={lint_name}"),
            ));

            if let TomlLint::Config(config) = lint {
                let cfgs = config
                    .config
                    .get("check-cfg")
                    .and_then(toml::Value::as_array);

                for cfg in cfgs.into_iter().flatten().filter_map(toml::Value::as_str) {
                    check_cfg.push("--check-cfg".to_string());
                    check_cfg.push(cfg.to_string());
                }
            }
        }
    }

    // Cargo orders the flags by priority and then by the lint's name without
    // its tool, in reverse, and a later flag overrides an earlier one.
    flags.sort();

    flags
        .into_iter()
        .map(|(_, _, flag)| flag)
        .chain(check_cfg)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolver_defaults_follow_cargo() {
        let resolver = |manifest: &str| {
            let manifest: TomlManifest = toml::from_str(manifest).unwrap();

            resolver(&manifest).to_string()
        };

        assert_eq!(resolver("[workspace]\nresolver = \"2\""), "2");
        assert_eq!(resolver("[workspace]\nmembers = []"), "1");
        assert_eq!(resolver("[package]\nedition = \"2018\""), "1");
        assert_eq!(resolver("[package]\nedition = \"2021\""), "2");
        assert_eq!(resolver("[package]\nedition = \"2024\""), "3");
        assert_eq!(
            resolver(
                "[package]\nedition.workspace = true\n[workspace.package]\nedition = \"2021\""
            ),
            "2"
        );
        assert_eq!(
            resolver("[package]\nedition = \"2024\"\nresolver = \"1\""),
            "1"
        );
    }

    #[test]
    fn profiles_keep_their_shape() {
        let manifest: TomlManifest = toml::from_str(
            r#"
                [profile.release]
                opt-level = "s"
                lto = true

                [profile.release.package.serde]
                opt-level = 3
                rustflags = ["-C", "target-cpu=native"]
            "#,
        )
        .unwrap();
        let profiles = profiles(&manifest).unwrap().unwrap();

        assert_eq!(
            crate::emit::nix(&minijinja::Value::from(minijinja::value::Serde(profiles))),
            r#"{ release = { lto = true; opt-level = "s"; package = { serde = { opt-level = 3; rustflags = [ "-C" "target-cpu=native" ]; }; }; }; }"#
        );
    }

    #[test]
    fn finds_flags_switched_off() {
        let directory = std::env::temp_dir().join(format!("cargo-nix-{}", std::process::id()));
        let manifest = directory.join("Cargo.toml");

        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            &manifest,
            r#"
                [package]
                name = "my-crate"

                [lib]
                bench = false

                [[bin]]
                name = "tool"
                bench = false

                [[bench]]
                name = "speed"
                harness = false
            "#,
        )
        .unwrap();

        let off = switched_off(&read(&manifest).unwrap());

        std::fs::remove_dir_all(&directory).unwrap();

        let expected: SwitchedOff = [
            ("bench", "lib".to_string(), "my_crate".to_string()),
            ("bench", "bin".to_string(), "tool".to_string()),
            ("harness", "bench".to_string(), "speed".to_string()),
        ]
        .into();

        assert_eq!(off, expected);
    }

    #[test]
    fn lint_flags_follow_cargo_order() {
        let lints: TomlLints = toml::from_str(
            r#"
                [rust]
                unsafe_code = "forbid"
                unexpected_cfgs = { level = "warn", check-cfg = ["cfg(fuzzing)"] }

                [clippy]
                pedantic = { level = "warn", priority = -1 }
                enum_glob_use = "deny"
            "#,
        )
        .unwrap();

        assert_eq!(
            lint_flags(&lints),
            [
                "--warn=clippy::pedantic",
                "--forbid=unsafe_code",
                "--warn=unexpected_cfgs",
                "--deny=clippy::enum_glob_use",
                "--check-cfg",
                "cfg(fuzzing)",
            ]
        );
    }

    // `cargo build -v` passes these in this order: the tool prefix takes no
    // part in the sort.
    #[test]
    fn lint_names_sort_without_their_tool() {
        let lints: TomlLints = toml::from_str(
            r#"
                [rust]
                unsafe_code = "warn"

                [clippy]
                unwrap_used = "warn"
            "#,
        )
        .unwrap();

        assert_eq!(
            lint_flags(&lints),
            ["--warn=clippy::unwrap_used", "--warn=unsafe_code"]
        );
    }
}
