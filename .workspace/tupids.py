"""The `tupids` command of the tools shell. .workspace/tupids.nix wraps it."""

import fnmatch
import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Annotated

import typer

# What .workspace/tupids.nix knows when it builds the command: the system and the checkout's modules, each with the `name` its flake outputs carry, its
# `dir` from the top of the checkout and its `apps`, each with its description.
DATA = json.loads(Path(os.environ["TUPIDS_DATA"]).read_text())
MODULES = DATA["modules"]

cli = typer.Typer(no_args_is_help=True, help="The workspace's command.")

PINS = ".workspace/npins"
RECURSIVE_HELP = "Run in every module, not only yours."
SHOW_HELP = "List the apps that match, and run nothing."


def checkout() -> Path:
    top = subprocess.run(
        ["git", "rev-parse", "--show-toplevel"],
        check=True,
        capture_output=True,
        text=True,
    )
    return Path(top.stdout.strip())


def attribute(module: dict, app: str) -> str:
    return f"{module['name']}/{app}" if module["name"] else app


def current(top: Path) -> dict:
    """The module with the longest folder at or above the one you are in."""
    here = Path.cwd().resolve().relative_to(top.resolve())
    above = [
        module
        for module in MODULES
        if Path(module["dir"]) == here or Path(module["dir"]) in here.parents
    ]
    return max(above, key=lambda module: len(Path(module["dir"]).parts))


def chosen(target: str, recursive: bool, top: Path) -> tuple[list[dict], str]:
    """The modules and the app of `[<modules>:]<app>`, where both parts may be globs."""
    path, colon, app = target.rpartition(":")
    if colon:
        modules = [
            module for module in MODULES if fnmatch.fnmatchcase(module["name"], path)
        ]
    elif recursive:
        modules = MODULES
    else:
        modules = [current(top)]

    return modules, app


# A completion may come with a hint, which fish and zsh show next to it.
def complete_app(ctx: typer.Context, incomplete: str) -> list[tuple[str, str]]:
    # The names come from the build of this command, since asking nix takes too long for a
    # completion. A completion that fails prints nothing.
    try:
        modules, app = chosen(incomplete, ctx.params.get("recursive"), checkout())
    except Exception:
        return []

    apps = {}
    for module in modules:
        apps.update(module["apps"])

    typed = incomplete[: len(incomplete) - len(app)]
    found = sorted(
        (typed + name, hint) for name, hint in apps.items() if name.startswith(app)
    )
    # Before the `:` the modules are offered too, each ending in the `:` its app comes after.
    if not typed:
        found += [
            (module["name"] + ":", module["dir"])
            for module in MODULES
            # A module without apps has nothing to run.
            if module["apps"] and module["name"].startswith(incomplete)
        ]

    return found


def available(top: Path) -> list[tuple[dict, str]]:
    """Every app the checkout has now, with its module."""
    names = json.loads(
        subprocess.run(
            [
                "nix",
                "eval",
                "--json",
                f"{top}#apps.{DATA['system']}",
                "--apply",
                "builtins.attrNames",
            ],
            check=True,
            stdout=subprocess.PIPE,
            text=True,
        ).stdout
    )
    found = []
    for name in names:
        # A member's apps are under each module above it too. The longest name is the member's.
        owners = [
            module
            for module in MODULES
            if not module["name"] or name.startswith(module["name"] + "/")
        ]
        # A workspace also has its project's apps without the project's name, which no module owns.
        if owners:
            module = max(owners, key=lambda module: len(module["name"]))
            found.append((module, name.removeprefix(module["name"]).removeprefix("/")))

    return found


def programs(top: Path, attributes: list[str]) -> dict[str, str]:
    """The program of each of these apps that exists, built if it is not in the store yet.

    One `nix run` per module evaluates the flake once per module, which took several seconds for
    `tupids run -r fmt`. nix is asked once for all of them here.
    """
    # A JSON list of strings without its commas is a nix list.
    wanted = json.dumps(attributes, separators=(" ", ":")).replace("${", "\\${")
    found = json.loads(
        subprocess.run(
            [
                "nix",
                "eval",
                "--json",
                f"{top}#apps.{DATA['system']}",
                "--apply",
                f"""apps: builtins.listToAttrs (builtins.concatMap (name:
                  if apps ? ${{name}}
                  then [{{
                    inherit name;
                    value = {{
                      inherit (apps.${{name}}) program;
                      needs = builtins.attrNames (builtins.getContext apps.${{name}}.program);
                    }};
                  }}]
                  else []) {wanted})""",
            ],
            check=True,
            stdout=subprocess.PIPE,
            text=True,
        ).stdout
    )
    missing = [
        f"{path}^*" if path.endswith(".drv") else path
        for app in found.values()
        if not Path(app["program"]).exists()
        for path in app["needs"]
    ]
    if missing:
        subprocess.run(["nix", "build", "--no-link", *missing], check=True)

    return {name: app["program"] for name, app in found.items()}


# `r` is `run` under a shorter name. It is hidden so that help and completion list one of them.
@cli.command("r", hidden=True, context_settings={"allow_extra_args": True})
@cli.command(context_settings={"allow_extra_args": True})
def run(
    ctx: typer.Context,
    target: Annotated[
        str,
        typer.Argument(
            metavar="[MODULES:]APP",
            help="The app, such as fmt. `cargo-nix:fmt` names its module, and both parts take `*`.",
            autocompletion=complete_app,
        ),
    ],
    recursive: Annotated[
        bool,
        typer.Option("--recursive", "-r", help=RECURSIVE_HELP),
    ] = False,
    show: Annotated[bool, typer.Option("--show", help=SHOW_HELP)] = False,
) -> None:
    """Run an app of the module you are in, from its folder. Arguments after `--` go to the app."""
    # Only what follows `--` is the app's, as with `nix run`. Typer also collects a stray argument
    # before it, which is refused here.
    arguments = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    if ctx.args != arguments:
        typer.echo("tupids: arguments for the app go after `--`", err=True)
        raise typer.Exit(2)

    top = checkout()
    modules, app = chosen(target, recursive, top)
    # A plain name is looked up together with its program below, which saves asking nix twice.
    if show or any(character in app for character in "*?["):
        pairs = [
            (module, name)
            for module, name in available(top)
            if module in modules and fnmatch.fnmatchcase(name, app)
        ]
    else:
        pairs = [(module, app) for module in modules]

    if not show:
        found = programs(top, [attribute(*pair) for pair in pairs])
        pairs = [pair for pair in pairs if attribute(*pair) in found]

    if not pairs:
        typer.echo(f"tupids: no app matches {target}", err=True)
        raise typer.Exit(1)

    for module, name in pairs:
        if show:
            typer.echo(f"{module['name']}:{name}")
            continue

        if len(pairs) > 1:
            typer.echo(f"==> {module['name']}:{name}", err=True)

        result = subprocess.run(
            [found[attribute(module, name)], *arguments], cwd=top / module["dir"]
        )
        if result.returncode != 0:
            raise typer.Exit(result.returncode)


def source(pin: dict) -> str:
    """Where a pin comes from, as short as its kind allows."""
    repository = pin.get("repository", {})
    if "owner" in repository:
        return f"{repository['owner']}/{repository['repo']}"

    return repository.get("url") or pin.get("url") or ""


def complete_deps(ctx: typer.Context, incomplete: str) -> list[tuple[str, str]]:
    # npins' commands come from its own help, so they are right for the npins in use. After a
    # command the names of the pins are offered, for `update`, `remove` and the like.
    try:
        if not ctx.params.get("arguments"):
            listing = subprocess.run(
                ["npins", "--help"], capture_output=True, text=True
            ).stdout.split("Commands:")[1].split("\n\n")[0]
            found = [line.split(maxsplit=1) for line in listing.splitlines()]
            found = [command for command in found if len(command) == 2]
        else:
            pins = json.loads((checkout() / PINS / "sources.json").read_text())["pins"]
            found = [(name, source(pin)) for name, pin in pins.items()]
    except Exception:
        return []

    # Typer wraps a long hint over two lines, and the shell reads the second as a suggestion.
    return [
        (name, hint.split(". ")[0][:60])
        for name, hint in found
        if name.startswith(incomplete)
    ]


# npins has options and a help of its own, so nothing here is read as an option of tupids.
@cli.command(
    add_help_option=False,
    context_settings={"allow_extra_args": True, "ignore_unknown_options": True},
)
def deps(
    arguments: Annotated[
        list[str] | None,
        typer.Argument(
            metavar="[NPINS ARGS]...",
            help="What to pass to npins, such as `update nixpkgs`.",
            autocompletion=complete_deps,
        ),
    ] = None,
) -> None:
    """Change the pins in .workspace/npins with npins: add, update, remove, show."""
    # npins looks in ./npins by default. The pins are in .workspace/npins at the top of the
    # checkout, in the monorepo and in a workspace.
    os.execvpe(
        "npins",
        ["npins", *(arguments or [])],
        {**os.environ, "NPINS_DIRECTORY": str(checkout() / PINS)},
    )


@cli.command()
def repair() -> None:
    """Write the generated .workspace.toml and .envrc files."""
    # The script is built from the checkout as it is now. The one a dev shell could carry is from
    # when the shell was built, which is before the change to a mod.nix that the repair is for.
    top = checkout()
    script = subprocess.run(
        [
            "nix",
            "build",
            "--no-link",
            "--print-out-paths",
            f"{top}#tupids.{DATA['system']}.repair",
        ],
        check=True,
        stdout=subprocess.PIPE,
        text=True,
    ).stdout.strip()
    raise typer.Exit(subprocess.run([script, str(top)]).returncode)


# The hook asks nix for the modules' hooks at every commit, so it is never out of date. It only
# needs nix and git, since a commit from an editor has no dev shell.
HOOK = f"""#!/bin/sh
# Written by `tupids hooks`. Runs the git hooks of the modules that are turned on with it.
top=$(git rev-parse --show-toplevel) || exit
hook=$(nix build --no-link --print-out-paths "$top#tupids.{DATA['system']}.hooks") || exit
exec "$hook"
"""


def git(*arguments: str) -> subprocess.CompletedProcess:
    return subprocess.run(["git", *arguments], capture_output=True, text=True)


def complete_hooks(incomplete: str) -> list[tuple[str, str]]:
    return [
        (module["name"] or ".", module["dir"])
        for module in MODULES
        if module["hooks"] and (module["name"] or ".").startswith(incomplete)
    ]


HOOKS_HELP = "The modules, by name. `*` matches any part, and `.` is the top of the checkout."
HOOKS_OR_ALL = Annotated[
    list[str] | None,
    typer.Argument(metavar="[MODULES]...", help=HOOKS_HELP, autocompletion=complete_hooks),
]
ALL = Annotated[bool, typer.Option("--all", help="Every module in the list.")]

hooks_cli = typer.Typer(
    help="Choose the modules whose git hooks run before a commit. Without a command, pick them from a list."
)
cli.add_typer(hooks_cli, name="hooks")


def hookable() -> list[str]:
    """The modules that have hooks now, which a dev shell from before a change would not know."""
    return json.loads(
        subprocess.run(
            [
                "nix",
                "eval",
                "--json",
                f"{checkout()}#tupids.{DATA['system']}.hooks.modules",
            ],
            check=True,
            stdout=subprocess.PIPE,
            text=True,
        ).stdout
    )


def turned_on() -> set[str]:
    # The choice is kept in the checkout's git config, so it is yours and not part of a commit.
    return set(git("config", "--get-all", "tupids.hooks").stdout.split())


def listed(available: list[str], on: set[str]) -> list[str]:
    """The modules with hooks, then the ones that are on and have none any more.

    A module that lost its `gitHooks`, or is gone, stays in the list so that it can be turned off.
    """
    return available + sorted(on - set(available))


def label(name: str, available: list[str]) -> str:
    return name if name in available else f"{name} (has no hooks now)"


def matching(names: list[str], modules: list[str]) -> set[str]:
    found = {
        name for name in names if any(fnmatch.fnmatchcase(name, glob) for glob in modules)
    }
    if not found:
        typer.echo(f"tupids: no module with `gitHooks` matches {' '.join(modules)}", err=True)
        raise typer.Exit(1)

    return found


def show(available: list[str], on: set[str]) -> None:
    for name in listed(available, on):
        typer.echo(f"{'on ' if name in on else 'off'}  {label(name, available)}")


def foreign() -> Path | None:
    """The hook file, if it is someone else's and so not ours to write."""
    file = Path(git("rev-parse", "--git-path", "hooks/pre-commit").stdout.strip())
    if file.exists() and "tupids hooks" not in file.read_text(errors="replace"):
        return file

    return None


def save(on: set[str]) -> None:
    """Keep the choice, and have the hook file exist while any module is on."""
    file = foreign()
    if on and file:
        typer.echo(f"tupids: {file} is not from tupids, so it is left alone", err=True)
        raise typer.Exit(1)

    git("config", "--unset-all", "tupids.hooks")
    for name in sorted(on):
        git("config", "--add", "tupids.hooks", name)

    file = Path(git("rev-parse", "--git-path", "hooks/pre-commit").stdout.strip())
    if on:
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(HOOK)
        file.chmod(0o755)
    elif file.exists() and not foreign():
        file.unlink()


@hooks_cli.callback(invoke_without_command=True)
def hooks(ctx: typer.Context) -> None:
    if ctx.invoked_subcommand:
        return

    available = hookable()
    on = turned_on()
    names = listed(available, on)
    if not names:
        typer.echo("tupids: no module has `gitHooks`", err=True)
        raise typer.Exit(1)

    if not sys.stdin.isatty():
        typer.echo("tupids: the list needs a terminal. Use `tupids hooks install`", err=True)
        raise typer.Exit(2)

    # A press in the list saves at once, which a hook file of someone else's would refuse.
    if foreign():
        typer.echo(f"tupids: {foreign()} is not from tupids, so it is left alone", err=True)
        raise typer.Exit(1)

    # Loaded here because it takes a while, which every completion would pay for.
    from prompt_toolkit import Application
    from prompt_toolkit.key_binding import KeyBindings
    from prompt_toolkit.layout import FormattedTextControl, Layout, Window

    folders = {module["name"] or ".": module["dir"] for module in MODULES}
    width = max(len(name) for name in names)
    at = 0

    def rows() -> list[tuple[str, str]]:
        text = [("bold", "Git hooks before a commit"), ("ansibrightblack", "   space: on/off   a: all on/off   u: undo   q: done")]
        for index, name in enumerate(names):
            folder = folders.get(name, "")
            note = (
                "has no hooks now"
                if name not in available
                else "the top of the checkout"
                if folder == "."
                else folder
            )
            text += [
                ("bold", "\n > " if index == at else "\n   "),
                ("ansigreen bold", "on ") if name in on else ("ansibrightblack", "off"),
                ("bold" if index == at else "", f"  {name.ljust(width)}  "),
                ("ansibrightblack", note),
            ]

        return text

    keys = KeyBindings()
    # What was on before each change of this run, for the undo.
    before = []

    def change(wanted: set[str]) -> None:
        before.append(set(on))
        on.clear()
        on.update(wanted)
        save(on)

    @keys.add("up")
    @keys.add("k")
    def _(event) -> None:
        nonlocal at
        at = (at - 1) % len(names)

    @keys.add("down")
    @keys.add("j")
    def _(event) -> None:
        nonlocal at
        at = (at + 1) % len(names)

    @keys.add("space")
    @keys.add("enter")
    def _(event) -> None:
        change(on ^ {names[at]})

    @keys.add("a")
    def _(event) -> None:
        # All on, or all off when they already are. One without hooks now cannot be turned on.
        change(set() if set(available) <= on else on | set(available))

    @keys.add("u")
    def _(event) -> None:
        if before:
            wanted = before.pop()
            change(wanted)
            before.pop()

    @keys.add("q")
    @keys.add("escape")
    @keys.add("c-c")
    def _(event) -> None:
        event.app.exit()

    Application(
        layout=Layout(Window(FormattedTextControl(rows, show_cursor=False))),
        key_bindings=keys,
    ).run()


@hooks_cli.command("list")
def hooks_list() -> None:
    """Show the modules that have git hooks, and which are on."""
    show(hookable(), turned_on())


def named(names: list[str], modules: list[str] | None, everything: bool) -> set[str]:
    if everything:
        return set(names)

    if not modules:
        typer.echo("tupids: name the modules, or pass --all", err=True)
        raise typer.Exit(2)

    return matching(names, modules)


@hooks_cli.command()
def install(modules: HOOKS_OR_ALL = None, everything: ALL = False) -> None:
    """Turn the hooks of these modules on."""
    available = hookable()
    on = turned_on() | named(available, modules, everything)
    save(on)
    show(available, on)


@hooks_cli.command()
def uninstall(modules: HOOKS_OR_ALL = None, everything: ALL = False) -> None:
    """Turn the hooks of these modules off."""
    available = hookable()
    on = turned_on()
    on -= named(listed(available, on), modules, everything)
    save(on)
    show(available, on)


@hooks_cli.command()
def toggle(modules: HOOKS_OR_ALL = None, everything: ALL = False) -> None:
    """Turn the hooks of these modules on if they are off, and off if they are on."""
    available = hookable()
    on = turned_on()
    on ^= named(listed(available, on), modules, everything)
    save(on)
    show(available, on)


def complete_command(ctx: typer.Context, incomplete: str) -> list[tuple[str, str]]:
    commands = ctx.parent.command.commands
    return [
        (name, command.get_short_help_str(60))
        for name, command in commands.items()
        if not command.hidden and name != "help" and name.startswith(incomplete)
    ]


# `tupids help run` takes the one command and nothing after it, so it has no `--help` of its own.
@cli.command("help", add_help_option=False)
def help_(
    command: Annotated[
        str | None,
        typer.Argument(help="The command to explain.", autocompletion=complete_command),
    ] = None,
) -> None:
    """Show this help, or the help of a command."""
    explained = [command] if command and command != "help" else []
    cli([*explained, "--help"], prog_name="tupids")


if __name__ == "__main__":
    # The file's name in the nix store is not the command's.
    cli(prog_name="tupids")
