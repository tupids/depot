//! Compiles a crate's documentation tests into test executables.
//!
//! `rustdoc --test` compiles and runs doctests in one go, and the executables
//! it can leave behind are not libtest harnesses. This compiles the doctests
//! rustdoc extracts into a harness of its own, so they build in one
//! derivation and run in another, under nextest as well. The approach is from
//! https://github.com/ScuffleCloud/scuffle/tree/main/misc/utils/rust/doc

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use clap::Parser;
use minijinja::syntax::SyntaxConfig;
use minijinja::{Environment, context};
use serde_json::Value;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() {
    if let Err(error) = run(Arguments::parse()) {
        eprintln!("cargo-nix-doctest: {error}");
        std::process::exit(1);
    }
}

/// Compiles a crate's documentation tests into test executables.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    /// The file written by `rustdoc --test --output-format=doctest`.
    #[arg(long, value_name = "PATH")]
    extracted: PathBuf,

    /// The directory that gets `tests/`, holding the test executables, and
    /// `standalone/`, holding the doctests those start as programs of their own.
    #[arg(long, value_name = "PATH")]
    out_dir: PathBuf,

    /// The edition of a doctest that names none, which is the crate's.
    #[arg(long)]
    edition: String,

    /// Arguments for every rustc run: the crate, its dependencies and flags.
    #[arg(last = true)]
    rustc: Vec<String>,
}

struct Test {
    name: String,
    file: String,
    line: u64,
    edition: String,
    /// The doctest as a whole program.
    source: String,
    ignored: bool,
    should_panic: bool,
    no_run: bool,
    compile_fail: bool,
    error_codes: Vec<String>,
    /// True for a doctest that holds `#[test]` functions of its own.
    harness: bool,
    standalone: bool,
}

/// The format `rustdoc --output-format=doctest` writes, which is unstable.
const FORMAT_VERSION: u64 = 2;

fn run(arguments: Arguments) -> Result<()> {
    let triple = arguments
        .rustc
        .iter()
        .skip_while(|argument| *argument != "--target")
        .nth(1)
        .map(String::as_str)
        .unwrap_or_default();
    let tests = read(&arguments.extracted, &arguments.edition, triple)?;
    let tests_dir = arguments.out_dir.join("tests");
    let standalone_dir = arguments.out_dir.join("standalone");
    let work = PathBuf::from("doctest-work");

    std::fs::create_dir_all(&tests_dir)?;
    std::fs::create_dir_all(&work)?;

    let templates = templates()?;
    let merged = compile_merged(&arguments, &templates, &tests, &work)?;
    let mut cases = Vec::new();

    // shortcut: one rustc at a time. Run them in parallel if a crate with many
    // `compile_fail` or standalone doctests builds slowly.
    for (index, test) in tests.iter().enumerate() {
        // What the test does when it runs. With none of these it passes.
        let mut problem = None;
        let mut executable = None;
        let mut function = None;

        if test.ignored {
        } else if test.harness {
            // A doctest with its own tests is a test executable. It is started
            // like a standalone one, so `no_run` and `should_panic` apply to it.
            let path = standalone_dir.join(index.to_string());
            let mut command = rustc(&arguments, test, &format!("doctest_harness_{index}"));

            std::fs::create_dir_all(&standalone_dir)?;
            command
                .args(["--test", "--crate-type", "bin", "-o"])
                .arg(&path);
            check(compile(command, &test.source)?)?;

            if !test.no_run {
                executable = Some(path.display().to_string());
            }
        } else if test.compile_fail {
            problem = compile_fail(&arguments, test, &work, index)?;
        } else if let Some(crate_name) = merged.get(&index) {
            if !test.no_run {
                function = Some(format!("{crate_name}::test_{index}::__main_fn"));
            }
        } else {
            let path = standalone_dir.join(index.to_string());
            let mut command = rustc(&arguments, test, &format!("doctest_{index}"));

            std::fs::create_dir_all(&standalone_dir)?;
            command.args(["--crate-type", "bin", "-o"]).arg(&path);
            check(compile(command, &test.source)?)?;

            if !test.no_run {
                executable = Some(path.display().to_string());
            }
        }

        cases.push(context! {
            name => &test.name,
            file => &test.file,
            line => test.line,
            ignored => test.ignored,
            no_run => test.no_run,
            should_panic => test.should_panic,
            problem,
            executable,
            function,
        });
    }

    if cases.is_empty() {
        return Ok(());
    }

    let mut crates: Vec<String> = merged.into_values().collect();

    crates.sort();
    crates.dedup();

    let harness = templates.get_template("harness.rs")?;
    let link = |current: bool| -> Result<Output> {
        let source = harness.render(context! {
            crates => crates.clone(),
            cases => cases.clone(),
            current,
            runner_variable => format!("CARGO_TARGET_{}_RUNNER", triple.to_uppercase().replace('-', "_")),
        })?;

        let mut command = Command::new("rustc");

        // The `test` crate is unstable, and rustdoc's own harness uses it the
        // same way on a stable toolchain.
        command
            .env("RUSTC_BOOTSTRAP", "1")
            .args(&arguments.rustc)
            .args([
                "--edition",
                "2021",
                "--crate-name",
                "doctests",
                "--crate-type",
                "bin",
                "-L",
            ])
            .arg(&work)
            .arg("-o")
            .arg(tests_dir.join("doctests"));

        compile(command, &source)
    };

    let current = link(true)?;

    if current.status.success() {
        return Ok(());
    }

    // An error that is not about the entry point shows up both times, and
    // reads best against the current form.
    if link(false)?.status.success() {
        return Ok(());
    }

    check(current)
}

/// The Rust sources this writes, as templates.
fn templates() -> Result<Environment<'static>> {
    let mut environment = Environment::new();

    environment.set_syntax(
        SyntaxConfig::builder()
            .trim_blocks(true)
            .lstrip_blocks(true)
            .build()?,
    );
    // A `String`'s `Debug` form is a Rust string literal.
    environment.add_filter("literal", |value: String| format!("{value:?}"));
    environment.add_template("merged.rs", include_str!("templates/merged.rs.jinja"))?;
    environment.add_template("harness.rs", include_str!("templates/harness.rs.jinja"))?;

    Ok(environment)
}

/// Reads the doctests rustdoc extracted, leaving out code blocks in other
/// languages.
fn read(path: &Path, default_edition: &str, triple: &str) -> Result<Vec<Test>> {
    let mut tests = Vec::new();

    for line in std::fs::read_to_string(path)?.lines() {
        let extracted: Value = serde_json::from_str(line)?;
        let version = extracted["format_version"].as_u64();

        if version != Some(FORMAT_VERSION) {
            return Err(format!(
                "rustdoc wrote doctests in format {version:?}, and this reads format {FORMAT_VERSION}"
            )
            .into());
        }

        for doctest in extracted["doctests"].as_array().into_iter().flatten() {
            tests.extend(parse(doctest, default_edition, triple));
        }
    }

    Ok(tests)
}

fn parse(doctest: &Value, default_edition: &str, triple: &str) -> Option<Test> {
    let attributes = &doctest["doctest_attributes"];
    let code = &doctest["doctest_code"];
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let flag = |name: &str| attributes[name].as_bool().unwrap_or(false);

    // `ignore` is "All", "None", or the parts of the target triples to skip,
    // from a tag such as `ignore-wasm32`.
    let ignored = match &attributes["ignore"] {
        Value::String(which) => which == "All",
        some => some["Some"].as_array().is_some_and(|parts| {
            parts
                .iter()
                .any(|part| part.as_str().is_some_and(|part| triple.contains(part)))
        }),
    };

    if !flag("rust") {
        return None;
    }

    Some(Test {
        name: text(&doctest["name"]),
        file: text(&doctest["file"]),
        line: doctest["line"].as_u64().unwrap_or_default(),
        edition: attributes["edition"]
            .as_str()
            .unwrap_or(default_edition)
            .to_string(),
        source: [
            &code["crate_level"],
            &code["wrapper"]["before"],
            &code["code"],
            &code["wrapper"]["after"],
        ]
        .map(text)
        .concat(),
        ignored,
        should_panic: flag("should_panic"),
        no_run: flag("no_run"),
        compile_fail: flag("compile_fail"),
        error_codes: attributes["error_codes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text)
            .collect(),
        harness: flag("test_harness"),
        standalone: flag("standalone_crate"),
    })
}

/// Compiles the doctests of each edition together as one library, with one
/// module per test, as rustdoc does from the 2024 edition on. Returns the
/// crate each merged test is in, by the test's index.
///
/// A doctest that needs the crate root to itself, with `#![feature]` or a
/// `#[macro_export]` for example, stops its edition from compiling. Those
/// tests are left out of the result and get compiled one by one, which is
/// what rustdoc falls back to as well.
fn compile_merged(
    arguments: &Arguments,
    templates: &Environment,
    tests: &[Test],
    work: &Path,
) -> Result<BTreeMap<usize, String>> {
    let mut editions: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut merged = BTreeMap::new();

    for (index, test) in tests.iter().enumerate() {
        if !(test.ignored || test.harness || test.compile_fail || test.standalone) {
            editions.entry(&test.edition).or_default().push(index);
        }
    }

    for (edition, indices) in editions {
        let crate_name = format!("doctests_{edition}");
        let modules: Vec<_> = indices
            .iter()
            .map(|index| context! { index, source => &tests[*index].source })
            .collect();
        let source = templates
            .get_template("merged.rs")?
            .render(context! { tests => modules })?;
        let mut command = Command::new("rustc");

        command
            .args(&arguments.rustc)
            .args([
                "--edition",
                edition,
                "--crate-name",
                &crate_name,
                "--crate-type",
                "rlib",
                "--out-dir",
            ])
            .arg(work);

        if compile(command, &source)?.status.success() {
            merged.extend(indices.into_iter().map(|index| (index, crate_name.clone())));
        }
    }

    Ok(merged)
}

/// Compiles a doctest that is meant not to compile. Returns what is wrong
/// with the outcome, for the test to report when it runs.
fn compile_fail(
    arguments: &Arguments,
    test: &Test,
    work: &Path,
    index: usize,
) -> Result<Option<String>> {
    let mut command = rustc(arguments, test, &format!("doctest_{index}"));

    command.args(["--crate-type", "bin", "--out-dir"]).arg(work);

    let output = compile(command, &test.source)?;
    let errors = String::from_utf8_lossy(&output.stderr);
    let missing: Vec<&str> = test
        .error_codes
        .iter()
        .map(String::as_str)
        .filter(|code| !errors.contains(code))
        .collect();

    Ok(if output.status.success() {
        Some("the test is marked `compile_fail` and it compiled".to_string())
    } else if missing.is_empty() {
        None
    } else {
        Some(format!(
            "the compiler did not report {}",
            missing.join(", ")
        ))
    })
}

/// A rustc run for one doctest on its own.
fn rustc(arguments: &Arguments, test: &Test, crate_name: &str) -> Command {
    let mut command = Command::new("rustc");

    // With these two, rustc reports an error at the doctest's place in the
    // crate's source.
    command
        .env("UNSTABLE_RUSTDOC_TEST_PATH", &test.file)
        .env("UNSTABLE_RUSTDOC_TEST_LINE", test.line.to_string())
        .args(&arguments.rustc)
        .args(["--edition", &test.edition, "--crate-name", crate_name]);

    command
}

/// Runs a compiler on source given through its standard input.
fn compile(mut command: Command, source: &str) -> Result<Output> {
    let mut child = command
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(source.as_bytes())?;

    Ok(child.wait_with_output()?)
}

/// Shows what a failed compiler printed. A doctest's warnings stay hidden,
/// as they do under `cargo test`.
fn check(output: Output) -> Result<()> {
    if output.status.success() {
        return Ok(());
    }

    std::io::stderr().write_all(&output.stderr)?;

    Err("a doctest did not compile".into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::parse;

    fn doctest(attributes: serde_json::Value) -> serde_json::Value {
        json!({
            "file": "src/lib.rs",
            "line": 3,
            "name": "src/lib.rs - add (line 3)",
            "doctest_attributes": attributes,
            "doctest_code": {
                "crate_level": "extern crate a;\n",
                "code": "a::add();",
                "wrapper": { "before": "fn main() {\n", "after": "\n}" },
            },
        })
    }

    #[test]
    fn a_doctest_becomes_a_whole_program() {
        let test = parse(
            &doctest(json!({ "rust": true, "ignore": "None" })),
            "2021",
            "",
        )
        .unwrap();

        assert_eq!(test.source, "extern crate a;\nfn main() {\na::add();\n}");
        assert_eq!(test.edition, "2021");
        assert!(!test.ignored);
    }

    #[test]
    fn ignore_can_name_a_target() {
        let attributes =
            json!({ "rust": true, "ignore": { "Some": ["wasm32"] }, "edition": "2018" });
        let on_wasm = parse(
            &doctest(attributes.clone()),
            "2021",
            "wasm32-unknown-unknown",
        )
        .unwrap();
        let on_linux = parse(&doctest(attributes), "2021", "x86_64-unknown-linux-gnu").unwrap();

        assert!(on_wasm.ignored);
        assert!(!on_linux.ignored);
        assert_eq!(on_linux.edition, "2018");
    }

    #[test]
    fn other_languages_are_left_out() {
        assert!(
            parse(
                &doctest(json!({ "rust": false, "ignore": "None" })),
                "2021",
                ""
            )
            .is_none()
        );
    }
}
