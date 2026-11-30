//! Runs cargo-nextest over test executables that were compiled without cargo.
//!
//! nextest can run tests from two files in place of a cargo build: the
//! output of `cargo metadata`, and the list of test executables it would have
//! recorded itself. Both are written here from what the library knows. See
//! https://nexte.st/docs/ci-features/archiving/#manual-archives

use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Parser;
use serde_json::{Map, Value, json};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() {
    if let Err(error) = run(Arguments::parse()) {
        eprintln!("cargo-nix-nextest: {error}");
        std::process::exit(1);
    }
}

/// Runs cargo-nextest over test executables compiled without cargo.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    /// A JSON file listing the packages and where their test executables are.
    #[arg(long, value_name = "PATH")]
    spec: PathBuf,

    /// A directory to set up as the workspace root nextest sees. Its reports
    /// land in `target/nextest` under it.
    #[arg(long, value_name = "PATH")]
    root: PathBuf,

    /// Arguments for `cargo nextest run`.
    #[arg(last = true)]
    nextest: Vec<String>,
}

fn run(arguments: Arguments) -> Result<()> {
    let spec: Value = serde_json::from_str(&std::fs::read_to_string(&arguments.spec)?)?;
    let root = std::path::absolute(&arguments.root)?;
    let cargo_metadata = root.join("cargo-metadata.json");
    let binaries_metadata = root.join("binaries-metadata.json");

    // nextest refuses a workspace root that has no manifest. Each package's
    // source is a store path of its own, so this empty one stands in.
    std::fs::create_dir_all(&root)?;
    std::fs::write(root.join("Cargo.toml"), "")?;

    let (cargo, binaries) = metadata(&spec, &root)?;

    std::fs::write(&cargo_metadata, cargo.to_string())?;
    std::fs::write(&binaries_metadata, binaries.to_string())?;

    let status = Command::new("cargo-nextest")
        .args(["nextest", "run", "--cargo-metadata"])
        .arg(cargo_metadata)
        .arg("--binaries-metadata")
        .arg(binaries_metadata)
        .args(&arguments.nextest)
        .status()?;

    std::process::exit(status.code().unwrap_or(1));
}

/// What `cargo metadata` and `cargo nextest list --list-type binaries-only`
/// would print, cut down to the fields nextest reads.
fn metadata(spec: &Value, root: &Path) -> Result<(Value, Value)> {
    let target_dir = root.join("target");
    let mut packages = Vec::new();
    let mut members = Vec::new();
    let mut binaries = Map::new();

    for package in spec["packages"].as_array().into_iter().flatten() {
        let name = package["name"].as_str().unwrap_or_default();
        let manifest_dir = package["manifest_dir"].as_str().unwrap_or_default();
        let platform = if package["host"] == true {
            "host"
        } else {
            "target"
        };

        let id = format!(
            "path+file://{manifest_dir}#{name}@{}",
            package["version"].as_str().unwrap_or_default()
        );
        let mut targets = Vec::new();

        for binary in package["binaries"].as_array().into_iter().flatten() {
            let directory = Path::new(binary["directory"].as_str().unwrap_or_default());
            let doctests = binary["kind"] == "doctest";

            for path in executables(directory)? {
                let file_name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                // A doctest unit holds as many executables as the crate's
                // doctests needed, so its file names tell them apart.
                let binary_id = if doctests {
                    format!("{name}::doc/{file_name}")
                } else {
                    binary["id"].as_str().unwrap_or_default().to_string()
                };

                binaries.insert(
                    binary_id.clone(),
                    json!({
                        "binary-id": binary_id,
                        "binary-name": if doctests { json!(file_name) } else { binary["name"].clone() },
                        "package-id": id,
                        "kind": if doctests { json!("test") } else { binary["kind"].clone() },
                        "binary-path": path,
                        "build-platform": platform,
                    }),
                );
            }

            // nextest's `binary()` filters match the names of these.
            if !doctests {
                let kind = binary["kind"].as_str().unwrap_or_default();

                targets.push(json!({
                    "name": binary["name"],
                    "kind": [kind],
                    "crate_types": [if kind == "lib" { "lib" } else { "bin" }],
                    "src_path": format!("{manifest_dir}/Cargo.toml"),
                    "edition": package["edition"],
                }));
            }
        }

        // nextest runs a package's tests from the directory of its manifest
        // and sets `CARGO_MANIFEST_DIR` to it.
        packages.push(json!({
            "name": name,
            "version": package["version"],
            "id": id,
            "source": null,
            "dependencies": [],
            "targets": targets,
            "features": {},
            "manifest_path": format!("{manifest_dir}/Cargo.toml"),
            "edition": package["edition"],
        }));

        members.push(id);
    }

    Ok((
        json!({
            "version": 1,
            "packages": packages,
            "workspace_members": members,
            "workspace_default_members": members,
            "resolve": null,
            "workspace_root": root,
            "target_directory": target_dir,
        }),
        json!({
            "rust-build-meta": {
                "target-directory": target_dir,
                "base-output-directories": [],
                "non-test-binaries": {},
                "build-script-out-dirs": {},
                "linked-paths": [],
                "target-platforms": [{ "triple": spec["triple"], "target-features": "unknown" }],
                "target-platform": null,
            },
            "rust-binaries": binaries,
        }),
    ))
}

/// The test executables of one compiled unit, in a stable order.
fn executables(unit: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();

    for directory in ["tests", "benches"] {
        let Ok(entries) = std::fs::read_dir(unit.join(directory)) else {
            continue;
        };

        for entry in entries {
            found.push(entry?.path());
        }
    }

    found.sort();

    Ok(found)
}
