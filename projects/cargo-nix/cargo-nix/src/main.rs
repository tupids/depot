mod emit;
mod git;
mod manifest;
// Outside `src`, which only the generator sees, so cargo-nix-diff can share it.
#[path = "../shared/nix_diff.rs"]
mod nix_diff;
mod package;
mod paths;
mod settings;
mod workspace;

use std::error::Error;
use std::path::{Path, PathBuf};

use cargo_metadata::{CargoOpt, MetadataCommand};
use clap::Parser;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Writes a Cargo.nix describing a cargo workspace's dependency graph.
#[derive(Parser)]
#[command(version)]
struct Generate {
    /// The workspace's Cargo.toml. Defaults to the one cargo finds from the
    /// current directory.
    #[arg(long, value_name = "PATH")]
    manifest_path: Option<PathBuf>,

    /// Read the output of `cargo metadata --all-features --format-version 1`
    /// from this file instead of running cargo.
    #[arg(long, value_name = "PATH", conflicts_with = "manifest_path")]
    metadata: Option<PathBuf>,

    /// The file to write, or with `--check` to compare with. Defaults to
    /// `path` in the workspace's `[workspace.metadata.cargo-nix]`, or
    /// Cargo.nix next to its Cargo.lock.
    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,

    /// Copy each package's `[package.metadata]` table into the file, as
    /// `include-metadata = true` in `[workspace.metadata.cargo-nix]` does.
    #[arg(long)]
    include_metadata: bool,

    /// A command that formats the written file in place, given its path as
    /// the last argument, such as `nixfmt` or `"alejandra --quiet"`. The
    /// command is split on whitespace. `--check` writes nothing, so it runs
    /// no formatter.
    #[arg(long, value_name = "COMMAND")]
    formatter: Option<String>,

    /// Take the git repositories from this JSON file instead of hashing cargo's
    /// checkouts of them: a list of `{ url, rev, narHash, locations }`, where
    /// `locations` is a JSON file from each package's `name-version` to
    /// `{ subdir }`, its directory in the repository. `cargoNixCheck` and
    /// `generateCargoNix` pass it, since they run where nothing can be fetched.
    #[arg(long, value_name = "PATH")]
    git_locks: Option<PathBuf>,

    /// Write nothing, and fail if the file is not what it would be.
    #[arg(long)]
    check: bool,
}

fn main() {
    // As `cargo nix`, cargo passes the subcommand's name first.
    let arguments = std::env::args_os()
        .enumerate()
        .filter(|(index, argument)| !(*index == 1 && argument == "nix"))
        .map(|(_, argument)| argument);

    if let Err(error) = generate(Generate::parse_from(arguments)) {
        eprintln!("cargo-nix: {error}");
        std::process::exit(1);
    }
}

fn generate(cli: Generate) -> Result<()> {
    let check = cli.check;
    let formatter = cli.formatter.clone();
    let (output, cargo_nix) = render(cli)?;

    if !check {
        if let Some(directory) = output.parent() {
            std::fs::create_dir_all(directory)?;
        }

        std::fs::write(&output, cargo_nix)?;

        if let Some(formatter) = formatter {
            format(&formatter, &output)?;
        }

        return Ok(());
    }

    let directory = output
        .parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let current = match std::fs::read_to_string(&output) {
        Ok(current) => current,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!(
                "{} does not exist. Run the generator without `--check` to write it.",
                output.display()
            )
            .into());
        }
        Err(error) => return Err(format!("cannot read {}: {error}", output.display()).into()),
    };

    if current.trim().is_empty() {
        return Err(format!(
            "{} is empty. Run the generator without `--check` to write it.",
            output.display()
        )
        .into());
    }

    if let Some(diff) = nix_diff::diff(&current, &cargo_nix, directory)? {
        return Err(format!(
            "{} is out of date. Run the generator without `--check` to regenerate it.\n\n{diff}",
            output.display()
        )
        .into());
    }

    Ok(())
}

/// The Cargo.nix for the workspace, and the path it belongs at.
fn render(cli: Generate) -> Result<(PathBuf, String)> {
    let metadata = match &cli.metadata {
        Some(path) => MetadataCommand::parse(std::fs::read_to_string(path)?)?,
        None => run_cargo_metadata(cli.manifest_path.as_deref())?,
    };

    let root = metadata.workspace_root.as_std_path();
    let root_manifest = manifest::read(&root.join("Cargo.toml"))?;
    let checksums = manifest::read_checksums(&root.join("Cargo.lock"))?;
    let settings = settings::read(&metadata)?;
    let include_metadata = if cli.include_metadata {
        settings::IncludeMetadata::All
    } else {
        settings.include_metadata
    };

    let output = cli
        .output
        .unwrap_or_else(|| root.join(settings.path.as_deref().unwrap_or("Cargo.nix".as_ref())));
    // With `--metadata`, cargo ran inside Nix on a vendored copy, where no
    // repository can be fetched. Its git repositories then come from
    // `--git-locks`.
    let git = match (&cli.git_locks, &cli.metadata) {
        (Some(file), _) => git::from_json(file)?,
        (None, Some(_)) => git::Locks::default(),
        (None, None) => {
            let mut locks = git::Locks::default();

            locks.hash_checkouts(&repositories(&metadata)?)?;
            locks
        }
    };

    let cargo_nix = workspace::generate(
        &metadata,
        &checksums,
        &root_manifest,
        &include_metadata,
        &git,
    )?;

    Ok((output, cargo_nix))
}

/// Each git repository the workspace uses, once, with cargo's checkout of it
/// when there is one.
fn repositories(
    metadata: &cargo_metadata::Metadata,
) -> Result<Vec<(git::Repository, Option<PathBuf>)>> {
    let mut repositories: Vec<(git::Repository, Option<PathBuf>)> = Vec::new();

    for package in &metadata.packages {
        let Some(source) = &package.source else {
            continue;
        };

        let Some(repository) = git::repository(&source.repr) else {
            continue;
        };

        let repository = repository?;
        let checkout = package
            .manifest_path
            .parent()
            .and_then(|directory| git::checkout_root(directory.as_std_path()));

        if !repositories.iter().any(|(known, _)| *known == repository) {
            repositories.push((repository, checkout));
        }
    }

    Ok(repositories)
}

fn format(formatter: &str, file: &Path) -> Result<()> {
    let mut words = formatter.split_whitespace();
    let program = words.next().ok_or("`--formatter` is empty")?;
    let status = std::process::Command::new(program)
        .args(words)
        .arg(file)
        .status()
        .map_err(|error| format!("cannot run the formatter `{program}`: {error}"))?;

    if !status.success() {
        return Err(format!("the formatter `{formatter}` failed with {status}").into());
    }

    Ok(())
}

/// A Nix file's parsed form from `nix-instantiate --parse`, which leaves out
/// layout and comments and sorts attributes. Parsing from the file's own
/// directory keeps `./.` the same for both sides of a comparison.
fn run_cargo_metadata(manifest_path: Option<&std::path::Path>) -> Result<cargo_metadata::Metadata> {
    let mut command = MetadataCommand::new();

    if let Some(path) = manifest_path {
        command.manifest_path(path);
    }

    // With `--all-features` the resolve section lists every optional edge,
    // so each declared dependency maps to its locked package.
    command.features(CargoOpt::AllFeatures);
    command.other_options(vec!["--locked".to_string()]);

    Ok(command.exec()?)
}
