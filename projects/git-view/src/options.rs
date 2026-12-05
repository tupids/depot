//! Options that several commands share, and the options that are handed on to git.

use clap::{Arg, ArgAction, ArgMatches, Args, FromArgMatches};

#[derive(Args)]
#[group(multiple = false)]
pub struct Cut {
    /// Only fetch commits newer than this, for example '1 year ago'. In a fetch, an older date
    /// fetches more
    #[arg(long, visible_alias = "shallow-since")]
    pub since: Option<String>,

    /// Only fetch about this many commits of the branch. In a fetch, a larger number fetches
    /// more
    #[arg(long = "fetch-depth", visible_alias = "depth", value_name = "COMMITS")]
    pub depth: Option<usize>,
}

impl Cut {
    pub fn is_set(&self) -> bool {
        self.since.is_some() || self.depth.is_some()
    }
}

/// An option that is handed on to git as it is: the long name, the short name, the name of
/// its value if it takes one, and the help text.
type PassedOption = (
    &'static str,
    Option<char>,
    Option<&'static str>,
    &'static str,
);

/// Options of `git clone` that `git view clone` hands to it.
// shortcut: only options that leave the layout of the clone alone. --origin, --bare, --mirror,
// --filter, --separate-git-dir and the submodule options would break what the view sets up,
// and --quiet would not silence the messages of the view itself.
#[rustfmt::skip]
const CLONE_OPTIONS: &[PassedOption] = &[
    ("config", Some('c'), Some("KEY=VALUE"), "Set a config value in the view"),
    ("reference", None, Some("REPO"), "Borrow objects from a clone on this machine"),
    ("reference-if-able", None, Some("REPO"), "The same, and go on without it if it cannot be used"),
    ("dissociate", None, None, "Copy the borrowed objects, so the view does not depend on that clone"),
    ("shared", Some('s'), None, "Share the objects of a monorepo on this machine"),
    ("local", Some('l'), None, "Link the objects of a monorepo on this machine"),
    ("no-hardlinks", None, None, "Copy the objects of a monorepo on this machine"),
    ("no-tags", None, None, "Do not fetch tags"),
    ("upload-pack", Some('u'), Some("PATH"), "Path of git-upload-pack on the host of the monorepo"),
    ("server-option", None, Some("OPTION"), "An option for the server of the monorepo"),
    ("ipv4", Some('4'), None, "Use IPv4 addresses only"),
    ("ipv6", Some('6'), None, "Use IPv6 addresses only"),
    ("progress", None, None, "Show progress when the output is not a terminal"),
    ("verbose", Some('v'), None, "Let git clone say more"),
];

/// Options of `git fetch` that `git view fetch` hands to it.
// shortcut: --depth and --shallow-since are options of the view itself, with its own way of
// counting. --deepen and --shallow-exclude are not taken, because the cut of a view is a
// date. Options for the connection would not reach the listing of the branches, and the
// rest names remotes and refs, which a view sets up itself.
#[rustfmt::skip]
const FETCH_OPTIONS: &[PassedOption] = &[
    ("tags", Some('t'), None, "Fetch every tag of the monorepo"),
    ("no-tags", Some('n'), None, "Do not fetch tags"),
    ("prune", Some('p'), None, "Remove branches that the monorepo no longer has, which every fetch does"),
    ("progress", None, None, "Show progress when the output is not a terminal"),
    ("verbose", Some('v'), None, "Let git fetch say more"),
];

/// The options of one of the tables above that were given, as arguments for git. FETCH picks
/// the table.
pub struct Passed<const FETCH: bool>(pub Vec<String>);

impl<const FETCH: bool> Passed<FETCH> {
    const OPTIONS: &'static [PassedOption] = if FETCH { FETCH_OPTIONS } else { CLONE_OPTIONS };

    const HEADING: &'static str = if FETCH {
        "Options of git fetch"
    } else {
        "Options of git clone"
    };
}

impl<const FETCH: bool> FromArgMatches for Passed<FETCH> {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let mut args = Vec::new();

        for (name, _, value, _) in Self::OPTIONS {
            if value.is_none() {
                if matches.get_flag(name) {
                    args.push(format!("--{name}"));
                }

                continue;
            }

            for value in matches.get_many::<String>(name).into_iter().flatten() {
                args.push(format!("--{name}={value}"));
            }
        }

        Ok(Self(args))
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;

        Ok(())
    }
}

impl<const FETCH: bool> Args for Passed<FETCH> {
    fn augment_args(mut command: clap::Command) -> clap::Command {
        for (name, short, value, help) in Self::OPTIONS {
            let mut arg = Arg::new(*name)
                .long(*name)
                .help(*help)
                .help_heading(Self::HEADING);

            if let Some(short) = short {
                arg = arg.short(*short);
            }

            arg = match value {
                Some(value) => arg.action(ArgAction::Append).value_name(*value),
                None => arg.action(ArgAction::SetTrue),
            };

            command = command.arg(arg);
        }

        command
    }

    fn augment_args_for_update(command: clap::Command) -> clap::Command {
        Self::augment_args(command)
    }
}
