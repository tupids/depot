use clap::CommandFactory;
use clap_complete::Shell;

use crate::Cli;

/// The name that the bash completions are generated for. clap_complete 4.6 writes two different
/// labels for a subcommand of a program with a dash in its name, so `git-ws edit --<tab>` would
/// find nothing. The script is registered for git-ws afterwards.
const BASH_NAME: &str = "gitws";

/// Git's own completion for bash hands `git ws` to a function of this name, with the words of
/// the whole `git` line. The function that clap writes wants them to start at this program.
const BASH_FOR_GIT: &str = r#"
_git_ws() {
    local words=(git-ws "${COMP_WORDS[@]:__git_cmd_idx+1}")
    local cword=$((COMP_CWORD - __git_cmd_idx))
    local COMP_WORDS COMP_CWORD

    COMP_WORDS=("${words[@]}")
    COMP_CWORD=$cword
    _gitws git-ws "${COMP_WORDS[COMP_CWORD]}" "${COMP_WORDS[COMP_CWORD-1]}"
}
"#;

/// The completions of `shell`, which a package installs. They are for the program `git-ws`,
/// because that is where the completion of git in fish and zsh looks for `git ws`.
pub fn completions(shell: Shell) -> String {
    let all = Cli::command();

    // The generators also offer the hidden commands, which only git and a package run.
    let offered = all.get_subcommands().filter(|sub| !sub.is_hide_set());
    let mut command = clap::Command::new("git-ws")
        .args(all.get_arguments().cloned())
        .subcommands(offered.cloned());
    let name = if shell == Shell::Bash {
        BASH_NAME
    } else {
        "git-ws"
    };
    let mut script = Vec::new();

    clap_complete::generate(shell, &mut command, name, &mut script);

    let script = String::from_utf8_lossy(&script).into_owned();

    if shell != Shell::Bash {
        return script;
    }

    // The lines that register the function end in the name of the program.
    let registered = script.replace(&format!(" {BASH_NAME}\n"), " git-ws\n");

    registered + BASH_FOR_GIT
}

/// Help text as the body of a manual page, shown as it is.
fn roff(help: &str) -> String {
    let mut body = String::from(".nf\n");

    for line in help.trim_end().lines() {
        // A line that starts with a dot or a quote would be read as a command.
        if line.starts_with(['.', '\'']) {
            body.push_str("\\&");
        }

        body.push_str(&line.replace('\\', "\\\\").replace('-', "\\-"));
        body.push('\n');
    }

    body.push_str(".fi\n");

    body
}

/// The manual page for `git ws --help`. Git answers that itself with `man git-ws` and
/// never starts this program, so the help has to exist as a file.
pub fn man_page() -> String {
    // The page is shown as it is, so the lines are wrapped here and not by man.
    let mut command = Cli::command().term_width(80);

    command.build();

    let mut page = String::from(
        ".TH GIT\\-WS 1\n.SH NAME\ngit\\-ws \\- workspaces of one project of a monorepo\n.SH DESCRIPTION\n",
    );

    page.push_str(&roff(&command.render_long_help().to_string()));
    page.push_str(".SH COMMANDS\n");

    for sub in command.get_subcommands_mut() {
        if sub.is_hide_set() || sub.get_name() == "help" {
            continue;
        }

        page.push_str(&format!(".SS git ws {}\n", sub.get_name()));
        page.push_str(&roff(&sub.render_long_help().to_string()));
    }

    page
}
