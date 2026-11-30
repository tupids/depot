//! Compares a checked-in Nix file with a freshly generated one by what they
//! mean, ignoring formatting and comments, and prints a diff when they differ.

#[path = "../../shared/nix_diff.rs"]
mod nix_diff;

use std::path::{Path, PathBuf};

use clap::Parser;

/// Fails, with a diff, when two Nix files parse to different expressions.
#[derive(Parser)]
struct Arguments {
    /// The file in the repository.
    checked: PathBuf,
    /// The file as it would be generated now.
    generated: PathBuf,
}

fn main() {
    let arguments = Arguments::parse();

    match run(&arguments) {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(error) => {
            eprintln!("cargo-nix-diff: {error}");
            std::process::exit(2);
        }
    }
}

/// True when the files mean the same.
fn run(arguments: &Arguments) -> Result<bool, Box<dyn std::error::Error>> {
    let checked = std::fs::read_to_string(&arguments.checked)
        .map_err(|error| format!("cannot read {}: {error}", arguments.checked.display()))?;
    let generated = std::fs::read_to_string(&arguments.generated)
        .map_err(|error| format!("cannot read {}: {error}", arguments.generated.display()))?;
    // Relative paths in the checked-in file resolve against its own directory.
    let directory = arguments
        .checked
        .parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or(Path::new("."));

    let Some(diff) = nix_diff::diff(&checked, &generated, directory)? else {
        return Ok(true);
    };

    print!("{diff}");

    Ok(false)
}
