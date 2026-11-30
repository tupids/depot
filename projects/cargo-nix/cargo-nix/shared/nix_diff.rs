//! Compares two Nix files by what they mean, so either can be formatted
//! however its repository likes. Shared by the generator's `--check` and
//! `cargo-nix-diff`.

use std::error::Error;
use std::io::Write;
use std::path::Path;

/// A unified diff of the two files laid out the same way, or `None` when they
/// parse to the same expression. Relative paths in both resolve against
/// `directory`.
pub(crate) fn diff(
    checked: &str,
    generated: &str,
    directory: &Path,
) -> Result<Option<String>, Box<dyn Error>> {
    let checked = laid_out(&parsed(checked, directory)?);
    let generated = laid_out(&parsed(generated, directory)?);

    if checked == generated {
        return Ok(None);
    }

    Ok(Some(
        similar::TextDiff::from_lines(&checked, &generated)
            .unified_diff()
            .context_radius(4)
            .header("checked in", "generated")
            .to_string(),
    ))
}

/// Puts each attribute and list item of nix-instantiate's one-line output on
/// its own line, indented by nesting, so a diff of two files shows where
/// they differ.
fn laid_out(parsed: &str) -> String {
    let mut out = String::with_capacity(parsed.len() * 2);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut line_start = true;
    // A line that holds only indentation is reused, so `;` before `}` leaves
    // no blank line.
    let newline = |out: &mut String, depth: usize| {
        let end = out.trim_end_matches(' ').len();

        out.truncate(end);

        if !out.ends_with('\n') {
            out.push('\n');
        }

        out.push_str(&"  ".repeat(depth));
    };

    for character in parsed.chars() {
        if in_string {
            out.push(character);
            in_string = !(character == '"' && !escaped);
            escaped = character == '\\' && !escaped;

            continue;
        }

        if character == ' ' && line_start {
            continue;
        }

        line_start = false;

        match character {
            '"' => {
                in_string = true;
                out.push(character);
            }
            '{' | '[' => {
                out.push(character);
                depth += 1;
                newline(&mut out, depth);
                line_start = true;
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(character);
            }
            ';' => {
                out.push(character);
                newline(&mut out, depth);
                line_start = true;
            }
            _ => out.push(character),
        }
    }

    out.push('\n');

    out
}

fn parsed(text: &str, directory: &Path) -> Result<String, Box<dyn Error>> {
    let mut child = std::process::Command::new("nix-instantiate")
        .args(["--store", "dummy://", "--parse", "-"])
        .current_dir(directory)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("comparing Nix files needs nix-instantiate on PATH: {error}"))?;

    // Written from another thread, so a large file cannot fill the stdout
    // pipe while stdin is still being written.
    let mut stdin = child.stdin.take().ok_or("nix-instantiate has no stdin")?;
    let input = text.to_string();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output()?;

    writer
        .join()
        .map_err(|_| "writing to nix-instantiate failed")??;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .trim()
            .to_string()
            .into());
    }

    Ok(String::from_utf8(output.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::laid_out;

    #[test]
    fn lays_out_one_entry_per_line() {
        let parsed = r#"({ a = "x; {y}"; b = [ ("c") ]; d = { }; })"#;

        assert_eq!(
            laid_out(parsed),
            "({\n  a = \"x; {y}\";\n  b = [\n    (\"c\")\n  ];\n  d = {\n  };\n})\n"
        );
    }
}
