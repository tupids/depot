# git ws

Shows one project of a git monorepo as a repository of its own. You clone only that project, and
plain `git pull`, `git push`, `git log` and `git rebase` work in it. Every commit keeps the hash it
has in the monorepo.

## Install

Build the program and put it on your `PATH` under the name `git-ws`. Git then runs it as `git ws`.

```sh
nix build .#git-ws     # result/bin/git-ws
cargo build --release    # target/release/git-ws
```

## Describe a workspace

A project says what its workspace shows in a `.workspace.toml` in its folder, committed in the
monorepo. The project's own files are at the top of the workspace. Each mapping adds another folder
or file of the monorepo:

```toml
sparse-exclude = ["tools/*"] # folders of the project that its workspace leaves out

[mappings]
".modules/a" = "/projects/a" # path in the workspace = path in the monorepo, the / is optional
".workspace" = "/.workspace"
"flake.nix" = "/flake.nix"

[metadata]
anything = "git ws does not read this table" # for your own tools
```

A file that a tool writes says so with `generated = "<command>"` at the top, and `git ws edit` then
leaves it alone. Any other key or table is refused.

`sparse-exclude` is for a project that holds other projects, such as the root of the monorepo. Each
entry is a path in the project's folder, where `*` and `?` match inside one folder name. Only
folders are left out, so a file such as `projects/.gitkeep` stays. A mapping can still show a folder
that is left out.

## Clone a project

```sh
git ws clone <monorepo>:projects/b [folder]
git ws clone --since='1 year ago' <monorepo>:projects/b    # only recent history
git ws clone --fetch-depth=1000 <monorepo>:projects/b      # about that many commits
git ws clone <monorepo>:/ [folder]                         # the root of the monorepo
```

Use git in the workspace as in any clone. Right after git makes a commit, the hooks of the workspace
turn it into the commit of the monorepo, with the hash that the push sends, and move your branch
onto it. The files stay as they are. So `git commit` prints one hash and `git log` the other. A
commit that cannot become a commit of the monorepo, such as one with a broken `.workspace.toml`, is
refused before your branch moves onto it, also from `git am` and `git merge`. After changing commits
that are already pushed, publish with `git push --force-with-lease`.

A cherry-pick or a revert of several commits and `git am` leave their commits in the layout of the
view, because git reads the stand-ins only when it starts. So does a commit made with the hooks off,
or by a tool that runs no hooks. The next commit, push or `git ws` command turns them into commits
of the monorepo, on every branch, on HEAD without a branch and in the stash. Until then `git log`
shows other hashes than the push sends.

The hooks only stop git for one of the refusals above. If `git ws` fails, crashes or is not
installed any more, git goes on without it and says so. The next `git ws` command catches up with
what git did, and writes the hooks again if they are missing or start a program that is gone.

In a workspace `origin` is the workspace itself, and the monorepo is the remote `ws@origin`.

A workspace cloned with `--since` or `--fetch-depth` gets older history later:

```sh
git ws fetch --since='3 years ago'
git ws fetch --unshallow
```

## Show another view

A view is one project of the monorepo, laid out by its `.workspace.toml`. `git ws switch` changes
the view and leaves the commit and the branch as they are:

```sh
git ws switch projects/c          # commits, changes and untracked files come along
git ws switch /                   # the root of the monorepo, if it has a `.workspace.toml`
git ws switch ./dotfiles          # a path that starts with ./ or ../ is from the current folder
git ws switch .                   # the current folder, such as a project in `.modules/c`
git ws stop                       # the whole monorepo, with nothing left out. Also `switch '*'`
git ws switch -                   # the view before this one, and -2 the one before that
git ws switch topic:projects/c    # git checks out topic first, then the view is shown
git ws status                     # the view, and where each of its folders comes from
```

A switch that also moves to another commit, by a branch or commit in front, wants your changes
committed or stashed first. On the same commit they come along.

A workspace cloned from a URL only has the files it has shown so far. A switch that has to download
more says how many, which is most of the monorepo for `git ws stop`, and asks before it goes on.
`--yes` skips the question, and a script is not asked.

### Worktrees

Each worktree of a workspace has a view of its own. `git worktree add` gives the new worktree the
view of the one it was run in, and a switch in one worktree leaves the others as they are. A commit
made in one view is a commit of the monorepo right away, so every other worktree reads it in its own
view.

```sh
git worktree add ../topic -b topic    # shows the view of this worktree
git -C ../topic ws switch projects/c  # only ../topic shows projects/c
```

### A commit that changes files outside the view

A commit can change files that the view does not show, such as one you made in another view. It
comes along in a switch, and a push from any view pushes all of it. Git itself only sees the part in
the view, so these would lose the rest and are refused, whether the commit is pushed or not:

```sh
git reset HEAD~                   # also --soft and --hard
git commit --amend
git rebase main                   # also `git pull --rebase`
git cherry-pick topic~3
git revert main~3
```

```
error: 04db8bb4 changes files outside of the workspace `/infrastructure`
  switch to a workspace which shows all the files, or stop the workspace with `git ws stop`
  to see the files: git --no-replace-objects show --stat 04db8bb4
```

The last line lists every file of the commit. Without `--no-replace-objects` git only shows the part
in the view.

A commit that was never in a view cannot be shown there, such as one that was made and dropped on
the whole monorepo. A `git rebase`, `git merge` or `git reset` onto it is refused. Run `git ws stop`
to use it.

## Go back

Every change of the view, the commit or the branch is an entry of the op log. That includes what
plain git does, such as `git switch`, `git commit` and `git pull`:

```sh
git ws op log
```

```
@{0}  *                         16db344  troy/ws   24 minutes ago  switch *
@{1}  b14cc0c /projects/git-ws  16db344  troy/ws   24 minutes ago  commit
@{2}  b14cc0c /projects/git-ws  6d79b84  detached  29 minutes ago  checkout 6d79b84
@{3}  2a05b86 /projects/a       6d79b84  troy/ws   30 minutes ago  switch /projects/a
```

A line has the name of the entry, the view, the commit, the branch, the time and what was run. A `*`
is the whole monorepo. The commit is the one the monorepo has. A commit that is still in the layout
of the view is printed as the commit that its push makes.

```sh
git ws switch b14cc0c      # that view again, on the commit that is checked out now
git ws op restore @{2}     # the view, the commit and the branch of that entry
git ws op restore -        # the entry before the newest. A second one goes forth again
git ws op undo             # one step back. Every further undo goes one more step back
git ws op redo             # one step forward again after an undo
```

No branch is moved for this. The branch of an entry is checked out while it still sits on the commit
of the entry. After it has moved on, the commit is checked out without a branch, and a warning says
so.

The hash of a view is the hash of a file in git, which `git cat-file -p b14cc0c` prints. To get the
hash of a view before it was shown:

```sh
git ws rev-parse topic:projects/c    # the view of projects/c as topic lays it out
```

For a script:

```sh
git ws op log -n 5 --date=iso      # relative, iso, iso-strict, unix, local or short
git ws op log --porcelain          # one entry on a line, with tabs between its fields
git ws op log --porcelain -z       # a NUL after each entry
git ws op log --color=always       # auto, always or never
git reflog show refs/ws/state      # the op log is the reflog of this ref
```

The fields of `--porcelain` are the number of the entry, the hash of the view, its location, the
commit, the branch as `refs/heads/<name>` or `detached`, the time in seconds since 1970, and what
was run. A `*` stands for the hash and the location of the whole monorepo. The hashes are whole.

Git expires the entries as it expires a reflog, after 30 days by default.
`gc.reflogExpireUnreachable` sets that.

A view from the op log lays the folders out as they were and keeps your edit of `.workspace.toml`,
so the next `git checkout` or pull lays the workspace out by the edit again. Take the edit back as
well to keep the old layout.

A switch that fails puts everything back as it was. One that was killed, or cut off by a power cut,
leaves the clone half changed. Every `git ws` command, `git pull` and `git push` then refuses to run
until this has put everything back:

```sh
git ws repair
```

## Push a view to another repository

`git ws materialize` prints a commit that has the files of a view, for a repository outside the
monorepo:

```sh
git ws materialize                           # the view that is shown, on the commit that is checked out
git ws materialize --from=projects/c         # another view, as `git ws switch` takes it
git ws materialize --from=main:projects/c    # the view on another branch or commit
git push --force <remote> "$(git ws materialize)":refs/heads/main
```

The commit has the files of the view, with the files that its mappings show and without the folders
that it leaves out. Below it is the whole history of the monorepo, with the hashes it has there. So
the other repository gets every file of the monorepo in its history, and only its tip looks like the
view.

To keep the monorepo out of the other repository:

```sh
git ws materialize --squash
```

The commit then has no history.

Either way the commit keeps the author, the date and the message of the monorepo commit. A
`Git-Workspace: <commit>:<view>` line at the end of the message names that commit and the view, in
the form that `--from` and `git ws switch` take. A `Co-authored-by` line names `git-ws` as the
second author.

The same view of the same commit is always the same commit. A new one replaces the one before, so
the push needs `--force`. A commit that is made in the other repository does not come back to the
monorepo.

The commit only has what is committed, so changed or untracked files are refused. The view is laid
out by the `.workspace.toml` that is committed, without `.workspace.local.toml` and without an edit
that is not committed. Commits of the branch that are still in the layout of the view are turned
into commits of the monorepo first, so the commit is built on the commits that the push sends.

```sh
git ws materialize --allow-dirty    # go on with changed files, which the commit leaves out
git ws materialize --allow-local    # lay the view out as the workspace shows it, with its own mappings
```

The commit can go to a branch of the monorepo too. A push through `origin` sends a commit that
`git ws materialize` made in this clone as it is, with its hash and the files of the view.

```sh
git push origin "$(git ws materialize)":refs/heads/release
```

## Change the mappings

Edit `.workspace.toml` in the workspace, then lay the workspace out by it and commit the file:

```sh
git ws switch
```

A pull that brings a changed `.workspace.toml` lays the workspace out again by itself.

`git ws edit` makes the usual edits for you, and keeps the comments and the spacing of the file.
Nothing moves until `git ws switch`, and `git ws status` lists what that would add and take away:

```sh
git ws edit add /projects/c                  # from the top of the monorepo, shown here as ./c
git ws edit add projects/c libs/c            # the slash is optional, and the second path says where
git ws edit add ./dotfiles                   # from the current folder
git ws edit remove libs/c                    # where it is shown, from the current folder
git ws edit sparse-exclude tools             # leave a folder of the project out
git ws edit sparse-exclude --remove tools    # and show it again
git ws edit --switch add /projects/c         # with --switch the workspace is laid out right away
```

`add` does not replace a mapping. Remove the old one first.

### Only in your checkout

`git ws edit --local` changes `.workspace.local.toml` next to `.workspace.toml`, for you alone:

```sh
git ws edit --local add /projects/c
```

Keep that file out of git with a line in `.gitignore`. It has the same form, and you can edit it by
hand too:

```toml
[mappings]
"libs/c" = "/projects/c"
```

An edit goes there without `--local` when a tool writes `.workspace.toml`, and `--shared` is then
refused. It also goes there when the workspace has no `.workspace.toml`. `remove` and
`sparse-exclude --remove` change the file that has the entry.

The file comes along to another project. A path that both files map fails the edit or the switch.
`git ws status` marks these mappings as `local`.

A folder with only a `.workspace.local.toml` is a workspace too, for you alone. Write the file in
the folder while the whole monorepo is shown, then `git ws switch` to it.

## Turn a clone into a workspace

```sh
git ws enable     # in a plain clone of the monorepo, which keeps showing all of it
git ws switch projects/b
git ws disable    # a plain clone again
```

Both list the git commands that change the clone, such as the one that renames the remote, and ask
before they run them. `--yes` skips the question.

In a workspace, `git ws enable` says that it is enabled already. If a hook or setting is missing or
out of date, such as after the workspace or this program has moved, it lists the commands that put
it right and asks the same way.

## Help

```sh
git ws help [command]
git ws man    # the manual page
```

To see where the time of a command goes, set `GIT_WS_TRACE`. Every step then has the time since the
start in front, and every git command that ran has the time it took:

```sh
GIT_WS_TRACE=1 git ws switch projects/c
GIT_WS_TRACE=1 git pull    # the hooks of the workspace are traced too
```

Colors follow `color.ui` of git. With its default they are left out in a pipe, with `NO_COLOR` set
and with `TERM=dumb`.

What git prints too has the color that git gives it: a commit is `color.diff.commit`, a branch is
`color.status.localBranch`, `detached` is `color.status.noBranch`, a mapping that `git ws status`
would add or take away is `color.diff.new` or `color.diff.old`, and a hint is `color.advice.hint`.
The rest has settings of its own, written as git writes its colors:

```sh
git config --global color.ws.hash "#ff8700"
```

The names are `tag`, `error`, `dim`, `hash` and `local`.

Git answers `git ws --help` itself with `man git-ws`. The nix package installs that manual page, and
completions for bash, fish and zsh that work after `git ws` and after `git-ws`. Without nix, write
them yourself:

```sh
git ws man > ~/.local/share/man/man1/git-ws.1
git ws completions fish > ~/.config/fish/completions/git-ws.fish    # or bash, zsh
```

## Limits

### Push

- Only branch updates can be pushed. Tags and branch deletes are refused.
- A merge of more than two workspace branches is refused.
- A merge where both sides changed the same file outside the workspace is refused. It has to be done
  in the monorepo.
- A custom push URL (`remote.origin.pushurl`) is not supported. `enable` refuses a clone that has
  one.
- A signed commit is signed again right after it is made, for the commit of the monorepo. The
  signature of a commit made in the view cannot be carried over.

### Switching projects

- Staged changes come back unstaged, and an added file comes back untracked.
- Going back to a project prepares all of its commits again. So does `git ws switch`.
- A branch with thousands of commits that are not pushed makes a switch take minutes.
- If git fails while it writes the files of the new layout, the files it had written stay behind as
  untracked files.
- After a power cut, `git ws repair` needs the files that git itself was writing at that moment to
  have survived. Git does not sync its refs and its index by default.
- Only one `git ws` command runs in a clone at a time. A second one fails at once.
- An untracked file that cannot be put back stays in `.git/ws-parked`. The next switch tries again,
  and `disable` refuses while the folder exists.
- A commit that adds files to a folder the workspace leaves out is refused.
- The untracked files of a `git stash -u` come back where the view that made the stash showed them.
- A stash entry that an earlier version of git ws left in the layout of another view stays as it is.
  Apply it in that view.
- After a switch that was killed, git refuses to move HEAD or a branch until `git ws repair`.
- A refused `git reset` has changed the index already. A refused `git reset --hard` or `git merge`
  has changed the files too. Run `git reset` for the index, or `git reset --hard` for the files.
- These are not checked for commits that change files outside the view: `git cherry-pick` and
  `git revert` with `--no-commit`, `git rebase --onto`, and a commit that is checked out without a
  branch.

### Worktrees

- With more than one worktree, each stand-in is a symbolic ref, and git cannot pack those. Every git
  command reads them, about 120 ms for 10,000 stand-ins. A clone with one worktree again packs them
  at the next `git ws` command.
- A worktree whose view does not change a commit reads it through a copy, whose message has one more
  newline at its end. Such a copy of a signed commit fails `git verify-commit`.
- A commit that git made without the hooks only becomes a commit of the monorepo in the worktree
  that has it checked out. Another worktree takes back a checkout of it until then.
- `enable` and `disable` refuse a clone with more than one worktree.
- `git worktree add` with the hooks off writes the files of the view of the worktree it ran in, and
  fails in a clone that has more than one worktree already. The next `git ws` command sets the new
  worktree up.

### History

- A commit from before the project existed cannot be shown as a workspace. Checked out without a
  branch, it shows the monorepo's layout.
- In a workspace made with `--since` or `--fetch-depth`, a branch that left the main line before the
  cut shares no history with it.
- `--fetch-depth` makes one connection for each doubling of the depth, about 10 for a depth of 1000.
- Only some options of `git clone` and `git fetch` are passed on. `git ws clone --help` and
  `git ws fetch --help` list them.

### Setup

- The workspace stores its own absolute path, and the path of this program. After moving either, run
  `git ws enable` in the workspace. A link to the program on the `PATH`, such as the one of a nix
  profile, is stored as it is, so an upgrade behind the link needs nothing.
- A workspace needs the `reference-transaction`, `post-checkout`, `pre-rebase` and `post-rewrite`
  hooks of the clone. `enable` and `switch` refuse a clone that has its own.
- `core.hooksPath` turns the hooks of a workspace off. `enable` checks for it in a plain clone.
  `clone` does not. Every `git ws` command warns about it, and catches up with what git did.
- `disable` deletes every ref under `refs/replace/`, also ones the workspace did not make. `enable`
  refuses a clone that already has some.
- `disable` checks out the whole monorepo. In a workspace made from a URL that downloads every file
  of it.

### Not tested

- A cancel (Ctrl-C) during the short step of a switch that swaps the refs and files. It was checked
  once by hand.
- `enable` on a shallow clone.
- A clone with several worktrees and thousands of stand-ins. Each stand-in is then a file of its own
  for each worktree, which every git command reads.
- The undo of an `enable` that failed halfway.

## Working on it

```sh
nix develop .#git-ws
cargo test --release    # about 30 seconds, needs git, and uses sshd if it is there
tupids run fmt
nix build .#checks.x86_64-linux.git-ws/clippy
```
