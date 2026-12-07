//! Checks UI tests: Rust files whose comments say how rustc must treat them,
//! in the syntax of ui_test (https://github.com/oli-obk/ui_test).
//!
//! `//@` headers at the top say whether the file must compile, fail to compile
//! or pass its tests, and `//~` annotations mark each diagnostic rustc must
//! report. rustc reports diagnostics as JSON, so they are matched by line,
//! level and message, never by rendered text.

use std::path::{Path, PathBuf};
use std::process::Command;

use clap::{Parser, Subcommand};
use regex_lite::Regex;
use serde_json::Value;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() {
    match run(Arguments::parse()) {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(error) => {
            eprintln!("cargo-nix-ui-test: {error}");
            std::process::exit(1);
        }
    }
}

/// Checks UI tests against what rustc reports for them.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Compiles a test, and runs it for `run-pass`, failing when the outcome
    /// is not what its headers and annotations say.
    Check {
        #[command(flatten)]
        test: TestArguments,

        /// The test's expanded code, as `expand` prints it, for a test with
        /// `//@ expand`.
        #[arg(long, value_name = "PATH")]
        expanded: Option<PathBuf>,

        /// The checked-in `<name>.expanded.rs`, when there is one.
        #[arg(long, value_name = "PATH")]
        snapshot: Option<PathBuf>,

        /// The program that starts the test executable of a `run-pass` test,
        /// such as an emulator, with its arguments.
        #[arg(long, default_value = "")]
        runner: String,
    },

    /// Prints a test's code with its macros expanded.
    Expand {
        #[command(flatten)]
        test: TestArguments,
    },
}

#[derive(clap::Args)]
struct TestArguments {
    /// The test, as rustc is given it and names it in diagnostics.
    #[arg(long, value_name = "PATH")]
    file: PathBuf,

    /// The edition of a test that names none.
    #[arg(long)]
    edition: String,

    /// Arguments for every rustc run: the dependencies and the flags.
    #[arg(last = true)]
    rustc: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    CheckPass,
    CheckFail,
    RunPass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Error,
    Warn,
    Note,
    Help,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Note => "NOTE",
            Level::Help => "HELP",
        }
    }
}

#[derive(Debug)]
enum Pattern {
    /// Part of the message.
    Text(String),
    Regex(Regex),
    /// An error code, such as `E0308`.
    Code(String),
}

impl std::fmt::Display for Pattern {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Pattern::Text(text) => write!(formatter, "`{text}`"),
            Pattern::Regex(regex) => write!(formatter, "/{regex}/"),
            Pattern::Code(code) => write!(formatter, "{code}"),
        }
    }
}

/// One `//~` annotation.
#[derive(Debug)]
struct Annotation {
    /// The line it is written on.
    written: usize,
    /// The line the diagnostic must be on.
    line: usize,
    level: Level,
    pattern: Pattern,
}

/// A test file's headers and annotations.
#[derive(Debug)]
struct Test {
    mode: Mode,
    edition: Option<String>,
    flags: Vec<String>,
    expand: bool,
    annotations: Vec<Annotation>,
}

/// One diagnostic rustc reported, or one of the notes and helps under it.
#[derive(Debug)]
struct Diagnostic {
    /// The line in the test it points at, if any.
    line: Option<usize>,
    level: Level,
    message: String,
    code: Option<String>,
}

fn run(arguments: Arguments) -> Result<bool> {
    match arguments.action {
        Action::Check {
            test,
            expanded,
            snapshot,
            runner,
        } => check(&test, expanded.as_deref(), snapshot.as_deref(), &runner),
        Action::Expand { test } => {
            let parsed = parse(&std::fs::read_to_string(&test.file)?)?;
            let output = rustc(&test, &parsed)
                .env("RUSTC_BOOTSTRAP", "1")
                .args(["--crate-type", "bin", "-Zunpretty=expanded"])
                .arg(&test.file)
                .output()?;

            if !output.status.success() {
                std::io::Write::write_all(&mut std::io::stderr(), &output.stderr)?;
                return Err("rustc could not expand the test".into());
            }

            std::io::Write::write_all(&mut std::io::stdout(), &output.stdout)?;

            Ok(true)
        }
    }
}

fn check(
    arguments: &TestArguments,
    expanded: Option<&Path>,
    snapshot: Option<&Path>,
    runner: &str,
) -> Result<bool> {
    let test = parse(&std::fs::read_to_string(&arguments.file)?)?;
    let file = arguments.file.display().to_string();
    let build = PathBuf::from("ui-build");
    let executable = build.join("test");
    let mut command = rustc(arguments, &test);
    let mut problems = Vec::new();

    std::fs::create_dir_all(&build)?;
    command.arg("--error-format=json");

    if test.mode == Mode::RunPass {
        command.args(["--test", "-o"]).arg(&executable);
    } else {
        command
            .args(["--crate-type", "bin", "--emit=metadata", "--out-dir"])
            .arg(&build);
    }

    let output = command.arg(&arguments.file).output()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut rendered = String::new();
    let mut diagnostics = Vec::new();

    for line in stderr.lines() {
        match serde_json::from_str::<Value>(line) {
            Ok(diagnostic) => {
                rendered.push_str(diagnostic["rendered"].as_str().unwrap_or_default());
                flatten(&diagnostic, &file, None, &mut diagnostics);
            }
            // rustc writes text for what is not a diagnostic, such as a crash.
            Err(_) => {
                rendered.push_str(line);
                rendered.push('\n');
            }
        }
    }

    problems.extend(compare(&test.annotations, diagnostics));

    match (test.mode, output.status.success()) {
        (Mode::CheckFail, true) => {
            problems.push("the test is `check-fail`, and it compiled".to_string())
        }
        (Mode::CheckPass | Mode::RunPass, false) => {
            problems.push("the test did not compile".to_string())
        }
        _ => {}
    }

    if test.mode == Mode::RunPass && output.status.success() {
        let mut words = runner.split_whitespace();
        let ran = match words.next() {
            Some(program) => Command::new(program)
                .args(words)
                .arg(&executable)
                .output()?,
            None => Command::new(&executable).output()?,
        };

        if !ran.status.success() {
            problems.push(format!(
                "the test's tests failed:\n{}{}",
                String::from_utf8_lossy(&ran.stdout),
                String::from_utf8_lossy(&ran.stderr)
            ));
        }
    }

    let name = arguments
        .file
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();

    match (test.expand, expanded, snapshot) {
        (true, Some(expanded), Some(snapshot)) => {
            let expected = std::fs::read_to_string(snapshot)?;
            let actual = std::fs::read_to_string(expanded)?;

            if expected != actual {
                problems.push(format!(
                    "the expanded code differs from `{name}.expanded.rs`. Write it with the result's `.bless`:\n{}",
                    similar::TextDiff::from_lines(&expected, &actual)
                        .unified_diff()
                        .header(&format!("{name}.expanded.rs"), "expanded")
                ));
            }
        }
        (true, Some(_), None) => problems.push(format!(
            "the test has `//@ expand` and no `{name}.expanded.rs`. Write it with the result's `.bless`"
        )),
        (true, None, _) => return Err("a test with `//@ expand` needs `--expanded`".into()),
        (false, _, Some(_)) => problems.push(format!(
            "`{name}.expanded.rs` is checked in, and the test has no `//@ expand`"
        )),
        (false, _, None) => {}
    }

    if problems.is_empty() {
        return Ok(true);
    }

    eprint!("{rendered}");
    eprintln!("\n{file} is not what it says:");
    for problem in problems {
        eprintln!("- {problem}");
    }

    Ok(false)
}

/// A rustc run for the test, without its output or crate type.
fn rustc(arguments: &TestArguments, test: &Test) -> Command {
    let stem = arguments
        .file
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let mut crate_name: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let mut command = Command::new("rustc");

    if crate_name.starts_with(|c: char| c.is_ascii_digit()) {
        crate_name.insert(0, '_');
    }

    command.args(&arguments.rustc).args(&test.flags).args([
        "--edition",
        test.edition.as_deref().unwrap_or(&arguments.edition),
        "--crate-name",
        &crate_name,
    ]);

    command
}

/// Reads a test's headers and annotations.
fn parse(source: &str) -> Result<Test> {
    let mut mode = None;
    let mut edition = None;
    let mut flags = Vec::new();
    let mut expand = false;
    let mut annotations: Vec<Annotation> = Vec::new();

    for (index, text) in source.lines().enumerate() {
        let written = index + 1;
        let trimmed = text.trim();

        if let Some(header) = trimmed.strip_prefix("//@") {
            let (key, value) = header.split_once(':').unwrap_or((header, ""));
            let key = key.trim();
            let value = value.trim();
            let named = match key {
                "check-pass" => Some(Mode::CheckPass),
                "check-fail" => Some(Mode::CheckFail),
                "run-pass" => Some(Mode::RunPass),
                "edition" => {
                    edition = Some(value.to_string());
                    None
                }
                "compile-flags" => {
                    flags.extend(value.split_whitespace().map(str::to_string));
                    None
                }
                "expand" => {
                    expand = true;
                    None
                }
                _ => return Err(format!("line {written}: no header is called `{key}`").into()),
            };

            if let Some(named) = named {
                if mode.is_some() {
                    return Err(format!(
                        "line {written}: the test already says whether it should pass"
                    )
                    .into());
                }

                mode = Some(named);
            }

            continue;
        }

        let Some((_, annotation)) = text.split_once("//~") else {
            continue;
        };

        let previous = annotations.last().map(|annotation| annotation.line);
        let (line, rest) = if let Some(rest) = annotation.strip_prefix('|') {
            let line =
                previous.ok_or_else(|| format!("line {written}: `//~|` follows no annotation"))?;

            (line, rest)
        } else {
            let up = annotation.chars().take_while(|c| *c == '^').count();
            let down = annotation[up..].chars().take_while(|c| *c == 'v').count();
            let line = (written + down)
                .checked_sub(up)
                .filter(|line| *line > 0)
                .ok_or_else(|| format!("line {written}: the annotation points above the file"))?;

            (line, &annotation[up + down..])
        };

        let rest = rest.trim();
        let (word, message) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let message = message.trim();
        let is_code = word.len() == 5
            && word.starts_with('E')
            && word[1..].chars().all(|c| c.is_ascii_digit());
        let (level, pattern) = if is_code && message.is_empty() {
            (Level::Error, Pattern::Code(word.to_string()))
        } else {
            let level = match word.trim_end_matches(':') {
                "ERROR" => Level::Error,
                "WARN" => Level::Warn,
                "NOTE" => Level::Note,
                "HELP" => Level::Help,
                other => {
                    return Err(format!(
                        "line {written}: `{other}` is no level. An annotation starts with ERROR, WARN, NOTE, HELP or an error code"
                    )
                    .into());
                }
            };
            let pattern = match message
                .strip_prefix('/')
                .and_then(|inner| inner.strip_suffix('/'))
            {
                Some(regex) => Pattern::Regex(Regex::new(regex)?),
                None if message.is_empty() => {
                    return Err(format!(
                        "line {written}: the annotation says nothing about the message"
                    )
                    .into());
                }
                None => Pattern::Text(message.to_string()),
            };

            (level, pattern)
        };

        annotations.push(Annotation {
            written,
            line,
            level,
            pattern,
        });
    }

    let errors = annotations
        .iter()
        .any(|annotation| annotation.level == Level::Error);
    let mode = match mode {
        Some(Mode::CheckPass | Mode::RunPass) if errors => {
            return Err("the test expects errors, and its header says it compiles".into());
        }
        Some(mode) => mode,
        None if errors => Mode::CheckFail,
        None => Mode::CheckPass,
    };

    Ok(Test {
        mode,
        edition,
        flags,
        expand,
        annotations,
    })
}

/// Adds a diagnostic and the notes and helps under it. A child without a
/// place of its own is at its parent's.
fn flatten(diagnostic: &Value, file: &str, parent: Option<usize>, into: &mut Vec<Diagnostic>) {
    let message = diagnostic["message"].as_str().unwrap_or_default();
    let spans = diagnostic["spans"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let level = match diagnostic["level"].as_str().unwrap_or_default() {
        "error" | "error: internal compiler error" => Level::Error,
        "warning" => Level::Warn,
        "note" => Level::Note,
        "help" => Level::Help,
        _ => return,
    };

    // The closing summaries, such as "aborting due to 2 previous errors",
    // point at nothing.
    if parent.is_none()
        && spans.is_empty()
        && (message.starts_with("aborting due to") || message.ends_with(" emitted"))
    {
        return;
    }

    let line = spans
        .iter()
        .filter(|span| span["is_primary"].as_bool().unwrap_or(false))
        .find_map(|span| line_in(span, file))
        .or(parent);

    into.push(Diagnostic {
        line,
        level,
        message: message.to_string(),
        code: diagnostic["code"]["code"].as_str().map(str::to_string),
    });

    for child in diagnostic["children"].as_array().into_iter().flatten() {
        flatten(child, file, line, into);
    }
}

/// The line of the test a span is on. A span inside a macro's expansion is at
/// the macro call in the test.
fn line_in(span: &Value, file: &str) -> Option<usize> {
    if span["file_name"].as_str() == Some(file) {
        return span["line_start"]
            .as_u64()
            .and_then(|line| usize::try_from(line).ok());
    }

    line_in(&span["expansion"]["span"], file)
}

/// What does not match: annotations no diagnostic matches, and errors and
/// warnings no annotation matches. Notes and helps may go unannotated.
fn compare(annotations: &[Annotation], diagnostics: Vec<Diagnostic>) -> Vec<String> {
    let mut left: Vec<Option<Diagnostic>> = diagnostics.into_iter().map(Some).collect();
    let mut problems = Vec::new();

    for annotation in annotations {
        let found = left.iter_mut().find(|slot| {
            slot.as_ref()
                .is_some_and(|diagnostic| matches(annotation, diagnostic))
        });

        match found {
            Some(slot) => *slot = None,
            None => problems.push(format!(
                "line {}: expected {} {} on line {}, and rustc reported none",
                annotation.written,
                annotation.level.name(),
                annotation.pattern,
                annotation.line
            )),
        }
    }

    for diagnostic in left.into_iter().flatten() {
        if !matches!(diagnostic.level, Level::Error | Level::Warn) {
            continue;
        }

        let place = match diagnostic.line {
            Some(line) => format!("line {line}"),
            None => "outside the test".to_string(),
        };

        problems.push(format!(
            "{place}: rustc reported {} `{}`, which no annotation expects",
            diagnostic.level.name(),
            diagnostic.message
        ));
    }

    problems
}

fn matches(annotation: &Annotation, diagnostic: &Diagnostic) -> bool {
    diagnostic.line == Some(annotation.line)
        && diagnostic.level == annotation.level
        && match &annotation.pattern {
            Pattern::Text(text) => diagnostic.message.contains(text.as_str()),
            Pattern::Regex(regex) => regex.is_match(&diagnostic.message),
            Pattern::Code(code) => diagnostic.code.as_deref() == Some(code.as_str()),
        }
}

#[cfg(test)]
mod tests {
    use super::{Diagnostic, Level, Mode, Pattern, compare, parse};

    fn diagnostic(line: usize, level: Level, message: &str) -> Diagnostic {
        Diagnostic {
            line: Some(line),
            level,
            message: message.to_string(),
            code: None,
        }
    }

    #[test]
    fn annotations_point_where_they_say() {
        let test = parse(
            "//@ edition: 2024\nfn main() {\n    let x: u32 = \"no\"; //~ ERROR mismatched\n    //~^ E0308\n    //~| HELP: /try/\n    //~v WARN unused\n    let y = 1;\n}\n",
        )
        .unwrap();
        let places: Vec<_> = test
            .annotations
            .iter()
            .map(|annotation| (annotation.line, annotation.level))
            .collect();

        assert_eq!(test.mode, Mode::CheckFail);
        assert_eq!(test.edition.as_deref(), Some("2024"));
        assert_eq!(
            places,
            [
                (3, Level::Error),
                (3, Level::Error),
                (3, Level::Help),
                (7, Level::Warn)
            ]
        );
        assert!(matches!(test.annotations[1].pattern, Pattern::Code(_)));
        assert!(matches!(test.annotations[2].pattern, Pattern::Regex(_)));
    }

    #[test]
    fn headers_must_agree_with_the_annotations() {
        assert!(parse("//@ check-pass\nfn main() {} //~ ERROR nope\n").is_err());
        assert!(parse("//@ check-pass\n//@ run-pass\n").is_err());
        assert!(parse("//@ checkpass\n").is_err());
        assert!(parse("fn main() {} //~ WARNING nope\n").is_err());
    }

    #[test]
    fn errors_and_warnings_must_be_annotated() {
        let test = parse("fn main() {} //~ ERROR expected\n").unwrap();
        let problems = compare(
            &test.annotations,
            vec![
                diagnostic(1, Level::Error, "expected this"),
                diagnostic(1, Level::Note, "a note may go unannotated"),
                diagnostic(1, Level::Warn, "a warning may not"),
            ],
        );

        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("a warning may not"));
    }

    #[test]
    fn an_annotation_needs_its_diagnostic() {
        let test = parse("fn main() {}\n//~^ WARN unused\n").unwrap();
        let problems = compare(
            &test.annotations,
            vec![diagnostic(2, Level::Warn, "unused")],
        );

        assert_eq!(problems.len(), 2);
    }
}
