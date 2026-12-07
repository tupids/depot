# `cargo doc`: one derivation per crate, then one merge that writes the pages
# they share (crate list, search index, implementors).
{
  lib,
  resolved,
  nameOf,
  derivationArguments,
  libTarget,
  crateName,
  ...
}: args: let
  inherit (resolved args "doc") crates toolchain;
  noDeps = args.noDeps or false;
  json = args.json or false;
  node = crate: {
    key = crate.metadata;
    inherit crate;
  };
  reachable = builtins.genericClosure {
    startSet = map node crates;
    operator = current: map (extern: node extern.crate) current.crate.deps;
  };
  isSelected = crate: lib.any (selected: selected.metadata == crate.metadata) crates;

  # A dependency is documented by its lib. A selected package also
  # gets its bins, except one that would land on the lib's pages.
  targetsOf = crate: let
    library = libTarget crate.package;
    enabled = target: lib.all (feature: lib.elem feature crate.features) (target.required_features or []);
    distinct = target: library == null || crateName target.name != crateName library.name;
  in
    lib.filter (target: target.doc or true) (
      lib.optional (library != null) library
      ++ lib.optionals (isSelected crate) (
        lib.filter (target: target.kind == "bin" && enabled target && distinct target) crate.package.targets
      )
    );

  # Two versions of a crate would write the same pages, as they do
  # under cargo. The one nearest the selection is kept.
  entries = lib.attrValues (
    lib.listToAttrs (
      lib.reverseList (
        lib.concatMap (
          crate:
            map (target: lib.nameValuePair (crateName target.name) {inherit crate target;}) (targetsOf crate)
        ) (
          if noDeps
          then crates
          else map (current: current.crate) reachable
        )
      )
    )
  );
  linkable =
    if noDeps
    then map (entry: crateName entry.target.name) entries
    else null;
  units =
    map (
      entry:
        entry.crate.unit {
          inherit (entry) target;
          doc = {
            inherit linkable json;
            # As with `cargo rustdoc -- <arguments>`, only the selected packages get
            # them.
            flags = lib.optionals (isSelected entry.crate) (args.flags or []);
          };
        }
    )
    entries;
in
  derivationArguments "doc" args (
    toolchain.host.pkgs.runCommand "${nameOf crates args}-doc${lib.optionalString json "-json"}"
    {
      nativeBuildInputs = [toolchain.rustdoc];
      inherit units;
      # rustdoc's `--read-doc-meta-dir`, which merges the crates' pages, is
      # unstable.
      RUSTC_BOOTSTRAP = "1";
    }
    (
      # Each crate's JSON is complete alone, so there is nothing to merge.
      if json
      then ''
        mkdir -p $out
        for unit in $units; do
          ln -s $unit/doc/*.json $out/
        done
      ''
      else ''
        descriptions=()
        for unit in $units; do
          descriptions+=(--read-doc-meta-dir "$unit/meta")
        done

        rustdoc -Zunstable-options -o $out "''${descriptions[@]}"

        mkdir -p $out/src
        for unit in $units; do
          for entry in $unit/doc/*; do
            if [[ ''${entry##*/} == src ]]; then
              ln -s $entry/* $out/src/
            else
              ln -s $entry $out/
            fi
          done
        done
      ''
    )
  )
