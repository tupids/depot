use clap::CommandFactory;

use crate::Cli;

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

/// The manual page for `git view --help`. Git answers that itself with `man git-view` and
/// never starts this program, so the help has to exist as a file.
pub fn man_page() -> String {
    // The page is shown as it is, so the lines are wrapped here and not by man.
    let mut command = Cli::command().term_width(80);

    command.build();

    let mut page = String::from(
        ".TH GIT\\-VIEW 1\n.SH NAME\ngit\\-view \\- views of one project of a monorepo\n.SH DESCRIPTION\n",
    );

    page.push_str(&roff(&command.render_long_help().to_string()));
    page.push_str(".SH COMMANDS\n");

    for sub in command.get_subcommands_mut() {
        if sub.is_hide_set() || sub.get_name() == "help" {
            continue;
        }

        page.push_str(&format!(".SS git view {}\n", sub.get_name()));
        page.push_str(&roff(&sub.render_long_help().to_string()));
    }

    page
}
