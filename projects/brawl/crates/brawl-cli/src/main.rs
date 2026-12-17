//! The `brawl` command.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};

use anyhow::Context;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use clap::{Parser, Subcommand};

mod library;
mod report;

use crate::library::{library, nar, store, write_node};
use crate::report::report;
use brawl_render::draw::{D2, Dot, Mermaid, render};
use sha2::{Digest, Sha256};

/// A CI system whose rules are written in nix.
#[derive(Parser)]
#[command(name = "brawl", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check the rules of a flake, which are its `brawl` output, and print the step graph of them.
    Plan {
        /// The flake, as a path or a flake reference.
        flake: String,
        /// A system to plan steps for. The `systems` of the `brawl` output if
        /// left out.
        #[arg(long = "system")]
        systems: Vec<String>,
    },

    /// Print what changed between two step graphs, and which usages of a secret need approving.
    Diff {
        old: PathBuf,
        new: PathBuf,
        /// Print the diff as JSON.
        #[arg(long)]
        json: bool,
    },

    /// Draw a step graph. Standard input if left out.
    Render {
        graph: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = Format::Mermaid)]
        format: Format,
        /// Draw only these projects. Can be given more than once.
        #[arg(long)]
        project: Vec<String>,
        /// Draw only these jobs, of any project drawn. Can be given more than once.
        #[arg(long)]
        job: Vec<String>,
    },

    /// Print the step graph of rules nix already wrote, as `brawl plan` does. The nix tests have
    /// rules and no flake.
    #[command(hide = true)]
    Lower { rules: PathBuf },

    /// Write the nix library to `dir`, which has to be missing. The tests of the library read it
    /// from there.
    #[command(hide = true)]
    Library { dir: PathBuf },
}

fn main() -> anyhow::Result<ExitCode> {
    match Cli::parse().command {
        Command::Plan { flake, systems } => plan(&flake, &systems),
        Command::Diff { old, new, json } => {
            let diff = brawl_render::diff::diff(&read_graph(Some(&old))?, &read_graph(Some(&new))?);
            if json {
                println!("{}", serde_json::to_string_pretty(&diff)?);
            } else {
                print!("{}", brawl_render::diff::show_diff(&diff));
            }

            Ok(ExitCode::SUCCESS)
        }
        Command::Render {
            graph,
            format,
            project,
            job,
        } => {
            let mut graph = read_graph(graph.as_deref())?;
            for wanted in project.iter().chain(&job) {
                let known = graph.projects.contains_key(wanted)
                    || graph
                        .projects
                        .values()
                        .any(|found| found.jobs.contains_key(wanted));
                anyhow::ensure!(known, "the graph has no project or job `{wanted}`");
            }

            graph
                .projects
                .retain(|name, _| project.is_empty() || project.contains(name));
            for found in graph.projects.values_mut() {
                found
                    .jobs
                    .retain(|name, _| job.is_empty() || job.contains(name));
            }
            print!(
                "{}",
                match format {
                    Format::Mermaid => render(&graph, &Mermaid),
                    Format::Dot => render(&graph, &Dot),
                    Format::D2 => render(&graph, &D2),
                }
            );

            Ok(ExitCode::SUCCESS)
        }
        Command::Lower { rules } => lower(&read_text(Some(&rules))?),
        Command::Library { dir } => {
            write_node(&dir, &library())
                .with_context(|| format!("cannot write the library to {}", dir.display()))?;

            Ok(ExitCode::SUCCESS)
        }
    }
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Format {
    Mermaid,
    Dot,
    D2,
}

fn plan(flake: &str, systems: &[String]) -> anyhow::Result<ExitCode> {
    // Pure evaluation only reads a store path fetched with its hash.
    let library = library();
    let digest = Sha256::digest(nar(&library));
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let Some(path) = store(&library, &hex)? else {
        return Ok(ExitCode::FAILURE);
    };

    // The path, its hash and the systems are written into the expression as nix strings, so
    // none of them is read as code. The flake reference is only ever an argument.
    let hash = format!("sha256-{}", BASE64_STANDARD.encode(digest));
    let systems: Vec<String> = systems.iter().map(|system| nix_string(system)).collect();
    let apply = format!(
        "import ((builtins.fetchTree {{ type = \"path\"; path = {}; narHash = {}; }}).outPath + \"/cli.nix\") {{ systems = [ {} ]; }}",
        nix_string(&path),
        nix_string(&hash),
        systems.join(" "),
    );
    let output = Process::new("nix")
        .args(["eval", "--json"])
        .arg(format!("{flake}#.brawl"))
        .args(["--apply", &apply])
        .stderr(std::process::Stdio::inherit())
        .output()
        .context("cannot run nix")?;
    if !output.status.success() {
        return Ok(ExitCode::FAILURE);
    }

    let text = String::from_utf8(output.stdout).context("nix printed rules that are not UTF-8")?;

    lower(&text)
}

/// `text` as a nix string literal, with nothing in it read as nix code.
fn nix_string(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace("${", "\\${");

    format!("\"{escaped}\"")
}

/// The contents of `file`, or standard input without one.
fn read_text(file: Option<&Path>) -> anyhow::Result<String> {
    match file {
        Some(file) => {
            std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))
        }
        None => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .context("cannot read standard input")?;

            Ok(text)
        }
    }
}

fn read_graph(file: Option<&Path>) -> anyhow::Result<brawl_rules::graph::Graph> {
    serde_json::from_str(&read_text(file)?).context("not a step graph `brawl plan` printed")
}

/// Checks the rules nix wrote and prints their step graph, or what is wrong with them.
fn lower(text: &str) -> anyhow::Result<ExitCode> {
    let rules: serde_json::Value = serde_json::from_str(text).context("the rules are not JSON")?;
    match brawl_rules::plan(&rules) {
        Ok(graph) => {
            println!("{}", serde_json::to_string_pretty(&graph)?);

            Ok(ExitCode::SUCCESS)
        }
        Err(problems) => {
            // Problems with one message at one attribute are one error, with each place the
            // attribute is used at.
            let mut groups: Vec<(String, Vec<&brawl_rules::Problem>)> = Vec::new();
            for problem in &problems {
                let key = match problem.place(&rules) {
                    Some((place, _)) => format!(
                        "{}:{}:{} {}",
                        place.file,
                        place.line,
                        place.column,
                        problem.short()
                    ),
                    None => problem.pointer.clone(),
                };
                match groups.iter_mut().find(|(found, _)| *found == key) {
                    Some((_, group)) => group.push(problem),
                    None => groups.push((key, vec![problem])),
                }
            }

            for (_, group) in &groups {
                eprintln!("{}", report(group, &rules));
            }

            Ok(ExitCode::FAILURE)
        }
    }
}

#[cfg(test)]
mod tests {

    // `nix-hash --type sha256` of a folder with `a` holding `b`, and `sub/c` holding `hello`.

    #[test]
    fn nix_string_escapes_code() {
        assert_eq!(super::nix_string(r#"a"b\c${d}"#), r#""a\"b\\c\${d}""#);
    }
}
