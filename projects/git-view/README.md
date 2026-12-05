# git view

Shows one project of a git monorepo as a repository of its own. You clone only that project, and
plain `git pull`, `git push`, `git log` and `git rebase` work in it. Every commit keeps the hash it
has in the monorepo.

## Install

Build the program and put it on your `PATH` under the name `git-view`. Git then runs it as
`git view`.

```sh
nix build .#git-view     # result/bin/git-view
cargo build --release    # target/release/git-view
```

## Describe a view

A project says what its view shows in a `view.toml` in its folder, committed in the monorepo. The
project's own files are at the top of the view. Each mapping adds another folder or file of the
monorepo:

```toml
[mappings]
".modules/a" = "projects/a" # path in the view = path in the monorepo
".workspace" = ".workspace"
"flake.nix" = "flake.nix"
```

## Clone a project

```sh
git view clone --view=projects/b <monorepo> [folder]
git view clone --view=projects/b --since='1 year ago' <monorepo>    # only recent history
git view clone --view=projects/b --fetch-depth=1000 <monorepo>      # about that many commits
```

Use git in the view as in any clone. A push turns your commits into monorepo commits and moves your
branch onto them. After changing commits that are already pushed, publish with
`git push --force-with-lease`.

In a view `origin` is the view itself, and the monorepo is the remote `remote-origin`.

A view cloned with `--since` or `--fetch-depth` gets older history later:

```sh
git view fetch --since='3 years ago'
git view fetch --unshallow
```

## Show another project

```sh
git view switch projects/c    # commits, changes and untracked files come along
git view stop                 # the whole monorepo
git view show                 # the project, and where each of its folders comes from
```

## Change the mappings

Edit `view.toml` in the view, then lay the view out by it and commit the file:

```sh
git view refresh
```

A pull that brings a changed `view.toml` lays the view out again by itself.

## Turn a clone into a view

```sh
git view enable     # in a plain clone of the monorepo, which keeps showing all of it
git view switch projects/b
git view disable    # a plain clone again
```

## Help

```sh
git view help [command]
git view man    # the manual page
```

Git answers `git view --help` itself with `man git-view`, and no man page is installed.

## Limits

### Push

- Only branch updates can be pushed. Tags and branch deletes are refused.
- A merge of more than two view branches is refused.
- A merge where both sides changed the same file outside the view is refused. It has to be done in
  the monorepo.
- A custom push URL (`remote.origin.pushurl`) is not supported. `enable` refuses a clone that has
  one.
- A signed commit is signed again with the key of whoever pushes. The author's signature cannot be
  carried over.

### Switching projects

- Staged changes come back unstaged, and an added file comes back untracked.
- Switching back to a project prepares all of its commits again. So does `git view refresh`.
- A branch with thousands of commits that are not pushed makes a switch take minutes.
- If git fails while it writes the files of the new layout, the files it had written stay behind as
  untracked files.
- An untracked file that cannot be put back stays in `.git/view-parked`. The next switch tries
  again, and `disable` refuses while the folder exists.
- Commits on a detached HEAD keep their old layout.
- A commit that was cherry-picked from another view keeps only the part that this view shows.

### History

- A commit from before the project existed cannot be shown as a view. Checked out without a branch,
  it shows the monorepo's layout.
- In a view made with `--since` or `--fetch-depth`, a branch that left the main line before the cut
  shares no history with it.
- `--fetch-depth` makes one connection for each doubling of the depth, about 10 for a depth of 1000.
- Only some options of `git clone` and `git fetch` are passed on. `git view clone --help` and
  `git view fetch --help` list them.

### Setup

- The view stores its own absolute path, and the path of this program. After moving either, run
  `git view install` in the view. A link to the program on the `PATH`, such as the one of a nix
  profile, is stored as it is, so an upgrade behind the link needs nothing.
- `core.hooksPath` turns the hooks of a view off. `enable` checks for it. `clone` and `install` do
  not.
- `disable` deletes every ref under `refs/replace/`, also ones the view did not make. `enable`
  refuses a clone that already has some.
- `disable` checks out the whole monorepo. In a view made from a URL that downloads every file of
  it.

### Not tested

- A cancel (Ctrl-C) during the short step of a switch that swaps the refs and files. It was checked
  once by hand.
- `enable` on a shallow clone, and on a clone with several worktrees.
- The undo of an `enable` that failed halfway.
- A `git stash` made in one layout and applied in another.

## Working on it

```sh
nix develop .#git-view
cargo test --release    # about 20 seconds, needs git, and uses sshd if it is there
tupids run fmt
nix build .#checks.x86_64-linux.git-view/clippy
```
