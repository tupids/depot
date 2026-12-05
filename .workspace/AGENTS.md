# Agent guidelines

depot is one repository for several people and several projects that have nothing to do with each
other. Every project has its own owner and its own rules. These guidelines hold in the monorepo and
in every workspace of it. Inside a project's folder, the project's own guidelines come first.

## Where you are

Look at the top of the checkout.

- **The monorepo** has `projects/`, `users/` and `infrastructure/`. Its top-level `AGENTS.md` shows
  the layout, and the depot's docs are in `docs/`.
- **A workspace** is one project cloned with git ws. The project's files are at the top, each
  project it depends on is in `.modules/<name>/`, and the depot's docs are in `.workspace/docs/`.

`README.md` in the docs lists the pages. Read the page for a part before you change it.

## Follow each project's guidelines

A project decides everything inside its folder: language, build, formatter, commit style, and
whether and how agents may work on it.

- Before you change a file, work out which project it belongs to. That is the nearest folder above
  it with a `mod.nix`. In a workspace, each folder in `.modules/` is another project.
- Then read that project's guidelines: its `AGENTS.md`, its `CONTRIBUTING.md`, its `README.md` and
  the docs in its folder. They apply to every file in the folder, and where they differ from this
  page they win.
- If a project says agents may not work on it, or only in some way, do as it says and tell the user.
- A project with no guidelines still has habits. Match the code and the commits that are already
  there.
- Let the user choose how far a change goes. When the most correct solution means a refactor or a
  larger change, and a small quick fix would also do the task, describe both and ask which they
  want. Do not pick the quick fix for them.
- If the project is not the user's own, warn them before either one. A hacky fix may not pass
  review, and a large change may not be merged. They should talk to the owner of the code and agree
  on a way forward first. `CODEOWNERS` in the monorepo names the owner.
- A task that touches several projects follows each project's rules in that project's files. Keep
  the changes in separate commits, each in its project's commit style.
- Do not change a project you were not asked to change. If the task cannot be done without it, stop
  and say which project and why.
- Code in one project never reads another project's folder by path. It names the other project in
  `workspace.depends` in its `mod.nix` and uses it by name.

## What holds everywhere

- The tree may have uncommitted work that is not yours. Never revert or reformat a change you did
  not make.
- Commit and push only when asked.
- Never run something that changes anything outside the checkout without being asked for exactly
  that. This covers a push, a release, and a deployment such as the `apply` and `destroy` apps of
  `infrastructure`.
- `.workspace.toml` and `.envrc` are generated. Do not edit them. Run `tupids repair` after you
  change `workspace`, `direnv` or `members` in a `mod.nix`.
- The pins are written by npins. Change them with `tupids deps`, never by hand.
- nix only sees files git knows about. Run `git add -N` on a new file before you build.
- Format a project with its own formatter: `tupids run fmt` in its folder, or `nix fmt` for
  everything.
- Verify with the checks of what you changed, such as
  `nix build .#checks.x86_64-linux.tether/clippy`. A project with git hooks has them as its
  `<project>/git-hooks` check. Do not build every check of the repository to test one project.
- Update the docs and comments your change makes wrong, in the same change.
- When you remove or rename something, remove it completely. Never add a test that it is gone, or an
  error message of its own for whoever still uses it.

`tupids` is the depot's command and is in every dev shell (`nix develop`). `tupids help` lists what
it does.

## Writing documentation

This holds for the depot's docs and for every project that has no rule of its own.

- Get straight to the point. Say what the thing is for, then cover its use cases, each with an
  example of how it is used.
- Keep it concise, short and precise. A doc passes on how something works at a high level, to
  someone who wants to use it.
- Never include what changes often: exact file or folder structure, implementation-specific logic,
  or how something works underneath. Such text is wrong after the next refactor, and the code
  already says it.
- Do not list every page of a set of docs anywhere but in its index. Link to the index.

## Changing the flake and `.workspace/`

The flake and this folder are the code that turns every project into one flake. Every project shares
them, and every workspace has them unchanged. A change to them in a workspace becomes a change to
the whole monorepo once pushed.

Only change them when the task is about that code itself, never to make one project work. Every
project is evaluated by this code, so a mistake here breaks all of them.

- Check that other projects still build the same. Compare the `drvPath` of their packages and checks
  before and after, and expect no difference except where you meant one.
- Check a change in a workspace as well as in the monorepo. `git ws clone <path>:<folder>` on a
  scratch clone gives one.
- No project's path is written in this code. Projects are found through the `members` of the
  `mod.nix` files and reach each other by name.
- Keep the help text of the `tupids` command and the command table in the docs in step with what the
  command does.
- Formatting and lints for this folder come from the monorepo's root project. In the monorepo run
  `nix fmt`, and build `checks.<system>.git-hooks`. A workspace does not check this folder.
