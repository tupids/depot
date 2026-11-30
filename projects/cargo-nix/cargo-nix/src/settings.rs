use std::collections::BTreeMap;
use std::path::PathBuf;

use cargo_metadata::Metadata;
use serde_json::Value;

use crate::Result;

/// Settings a workspace gives the generator in its `Cargo.toml`, under
/// `[workspace.metadata.cargo-nix]`, or else under
/// `[package.metadata.cargo-nix]` of the package at the workspace root.
#[derive(Debug, Default, PartialEq)]
pub struct Settings {
    /// Where Cargo.nix goes, relative to the workspace root.
    pub path: Option<PathBuf>,
    pub include_metadata: IncludeMetadata,
}

/// The packages whose `[package.metadata]` table is copied into Cargo.nix.
#[derive(Debug, Default, PartialEq)]
pub enum IncludeMetadata {
    #[default]
    None,
    All,
    Members,
    /// Packages by name, which matches every version, or by `name-version`,
    /// with the choice for every other package from `"*"`.
    Packages {
        packages: BTreeMap<String, bool>,
        rest: bool,
    },
}

impl IncludeMetadata {
    pub fn includes(&self, name: &str, key: &str, is_member: bool) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::Members => is_member,
            Self::Packages { packages, rest } => packages
                .get(key)
                .or_else(|| packages.get(name))
                .copied()
                .unwrap_or(*rest),
        }
    }

    /// The first package named in the table that `known` does not know.
    pub fn unknown(&self, known: impl Fn(&str) -> bool) -> Option<&str> {
        let Self::Packages { packages, .. } = self else {
            return None;
        };

        packages
            .keys()
            .map(String::as_str)
            .find(|name| !known(name))
    }

    fn parse(value: &Value) -> Result<Self> {
        const USAGE: &str = "`metadata.cargo-nix.include-metadata` takes true, false, \"members\", or a table from package name to true or false, with \"*\" for every other package";

        match value {
            Value::Bool(true) => Ok(Self::All),
            Value::Bool(false) => Ok(Self::None),
            Value::String(text) if text == "members" => Ok(Self::Members),
            Value::Object(entries) => {
                let mut packages = BTreeMap::new();
                let mut rest = false;

                for (name, include) in entries {
                    let Some(include) = include.as_bool() else {
                        return Err(format!("{USAGE}. `{name}` is not true or false.").into());
                    };

                    if name == "*" {
                        rest = include;
                    } else {
                        packages.insert(name.clone(), include);
                    }
                }

                Ok(Self::Packages { packages, rest })
            }
            _ => Err(USAGE.into()),
        }
    }
}

pub fn read(metadata: &Metadata) -> Result<Settings> {
    let workspace = metadata.workspace_metadata.get("cargo-nix");
    let package = metadata
        .root_package()
        .and_then(|package| package.metadata.get("cargo-nix"));

    match workspace.or(package) {
        Some(table) => parse(table),
        None => Ok(Settings::default()),
    }
}

fn parse(table: &Value) -> Result<Settings> {
    let Some(entries) = table.as_object() else {
        return Err("`metadata.cargo-nix` in Cargo.toml has to be a table".into());
    };

    let mut settings = Settings::default();

    for (key, value) in entries {
        match key.as_str() {
            "path" => {
                let Some(path) = value.as_str() else {
                    return Err("`metadata.cargo-nix.path` has to be a string".into());
                };

                settings.path = Some(PathBuf::from(path));
            }
            "include-metadata" => settings.include_metadata = IncludeMetadata::parse(value)?,
            other => {
                return Err(format!("`metadata.cargo-nix` has no setting `{other}`. It takes `path` and `include-metadata`.").into());
            }
        }
    }

    Ok(settings)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_both_settings() {
        let settings =
            parse(&json!({ "path": "nix/Cargo.nix", "include-metadata": true })).unwrap();

        assert_eq!(
            settings,
            Settings {
                path: Some(PathBuf::from("nix/Cargo.nix")),
                include_metadata: IncludeMetadata::All,
            }
        );
    }

    #[test]
    fn selects_packages_for_metadata() {
        let parse = |value| IncludeMetadata::parse(&value).unwrap();
        let table = parse(json!({ "*": true, "huge": false, "openssl-sys-0.9.1": false }));

        assert_eq!(parse(json!(false)), IncludeMetadata::None);
        assert!(parse(json!("members")).includes("server", "server-0.1.0", true));
        assert!(!parse(json!("members")).includes("serde", "serde-1.0.0", false));
        assert!(table.includes("serde", "serde-1.0.0", false));
        assert!(!table.includes("huge", "huge-2.0.0", false));
        assert!(!table.includes("openssl-sys", "openssl-sys-0.9.1", false));
        assert!(table.includes("openssl-sys", "openssl-sys-0.10.0", false));
        assert!(!parse(json!({ "server": true })).includes("cli", "cli-0.1.0", true));
        assert_eq!(
            table.unknown(|name| name == "huge"),
            Some("openssl-sys-0.9.1")
        );
        assert!(IncludeMetadata::parse(&json!("all")).is_err());
        assert!(IncludeMetadata::parse(&json!({ "server": "yes" })).is_err());
    }

    #[test]
    fn defaults_when_empty() {
        assert_eq!(parse(&json!({})).unwrap(), Settings::default());
    }

    #[test]
    fn refuses_unknown_settings() {
        assert!(parse(&json!({ "output": "x" })).is_err());
        assert!(parse(&json!({ "path": 1 })).is_err());
        assert!(parse(&json!("nix/Cargo.nix")).is_err());
    }
}
