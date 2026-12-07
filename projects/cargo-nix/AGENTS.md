# Agent guidelines

## The parts

- **The generator** is the `cargo-nix` binary in `cargo-nix/src`. It reads `cargo metadata` and
  writes **Cargo.nix**, which is generated and never edited by hand.
- **The library** is the Nix code in `nix/`, exported as the flake's `lib`. It turns Cargo.nix into
  one derivation per rustc invocation.
- **The helpers** are `cargo-nix-doctest`, `cargo-nix-nextest` and `cargo-nix-ui-test` in
  `cargo-nix/src/bin`. The library runs them inside builds. `nix/build.nix` builds them and the
  generator once, with the toolchain in `rust-toolchain.toml`, whatever toolchain a workspace uses.
  `cargo-nix-diff`, also there, compares a checked-in Nix file with a generated one by meaning, for
  the tests.
- **The book** is `docs/`, built with `just docs`. Its API reference is generated from the doc
  comments in `nix/` and the option declarations in `nix/options`.
- **The tests** are `tests/cases/<name>`, each a workspace and a `test.nix` with evaluation-time
  `facts` and built `checks`. `tests/omicron` is a large real workspace, built on request only.

## Working in the tree

- The tree usually has uncommitted work, and files may change while you work. Re-read a file before
  rewriting it, and never revert a change you did not make.
- Make the change that was asked for, then stop. Verify with quiet checks: `just check <name>` for
  one check, or `just check` for all of them. New files must be added with `git add -N` before Nix
  can see them.
- Regenerate every Cargo.nix with `just generate` after changing the generator or a test case's
  manifest. `just generate --check` only compares.
- Do not write probe edits into source files, and do not `git checkout` a file to undo one. Ask
  before a long build, such as all of omicron.
- Update every comment and doc your change affects, in the same change.
- Nothing is released yet. Every change may break the interface, and nothing (comments, errors,
  docs, the changelog) refers to how things used to be.
- Commit only when asked. When rewriting history, keep the existing commit messages. Never add a
  `Co-Authored-By` line or any other AI attribution.

### Commits

- One commit per coherent change: a feature, a refactor, a build change.
- Subject: `<type>(<area>): <imperative summary>`, at most 72 characters, lowercase after the colon.
  - The type is one of `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci` or `chore`.
  - The area is a part (`generator`, `lib`, `helpers`, `docs`, `tests`), or several joined with
    commas (`feat(generator,lib): ...`). Leave it out when the change spans the whole repository.
- Body: a few short lines on what changed and why. The comment style rules below apply.

## Comments

These apply to every language and file type, including Rust, nix, shell and config files.

- Most code needs no comment. Write one only where a reader would otherwise have to rediscover
  something: why complex logic is built the way it is, a constraint from outside the code, or a
  source.
- No comment when the names and code already say it. That includes a doc comment that restates an
  item's name or type.
- Otherwise one or two plain sentences on why: the reason, a constraint, or a source. Name the
  concrete file, flag or constraint. Two clear sentences beat one clever one.
- Keep paper and URL references, and the reasoning behind tuned numbers.
- No em or en dashes, no `--`, no clauses joined with semicolons, no "not X but Y" contrasts, no
  flourishes or riddle-like phrasing.
- Never start a comment, or a sentence in one, with a question word. Write "The state of the
  session.", not "What state the session is in."
- A comment above the wrong block, or one describing something removed, is worse than none.
- `/** */` doc comments on functions the library exports, and option `description`s, are user
  documentation: they render into the book. Describe what the user sees, never internals.
- A known limitation left on purpose gets a comment starting `shortcut:`, naming the limit and when
  to lift it.

## Rust

- Make invalid states unrepresentable: enums whose variants carry exactly their data, private fields
  with checked constructors where fields must agree, `NonZero*` where zero is meaningless.
- Use newtypes, not type aliases, for domain values. `Result<T>` aliases are fine.
- The generator's output is a template, `cargo-nix/src/templates/Cargo.nix.jinja`. Change the file's
  shape there, not by building Nix text in Rust.

## Rust formatting

rustfmt handles most of it. Beyond that:

- Leave a blank line after a closing brace that steps back out of an indentation level, before the
  next statement or item. Not when the next line is another closing brace, or continues the same
  expression (`.method()`, `else`). Not between `match` arms.

  ```rust
  let Some(running) = &mut self.0 else {
      self.0 = Some(Running::new(spectrum));

      return;
  };

  running.frame_count = running.frame_count.saturating_add(1);
  ```

- Keep consecutive `let` declarations together, then a blank line before the next statement that is
  not a declaration. A `let ... else` counts as logic.
- One `let` per variable. Never `let (a, b) = (x, y);` with a tuple literal on the right.
  Destructuring a tuple a function actually returns is fine.

## Writing docs

- Keep docs minimal. A page that restates the code goes stale with every change, so write only what
  a reader cannot get from the code quickly, and link to the file for the rest.
- Describe behaviour and contracts. Leave out the library's internals (which file does what, how a
  derivation is put together) unless the reader has to act on them.
- Leave out numbers that change: versions, timings, option lists. Point at the API reference or the
  file that holds them.
- Never state something that has not been checked against the code or a run. Every example must
  match the current options.
- When justifying a choice, compare it with the off-the-shelf option a reader would expect, such as
  cargo itself, crane or nixpkgs' `buildRustPackage`.
- Name the part you mean: the generator, the library, Cargo.nix, the helpers. Never a bare "the
  tool" where more than one part could be meant.
