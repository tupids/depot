# The coverage report of instrumented test runs: their profiles merged with
# llvm-profdata, and llvm-cov's lcov export over the executables they ran.
# Only the workspace's files are reported.
{lib}: {
  toolchain,
  name,
  # Derivations whose `profiles` directories hold the runs' .profraw files.
  runs,
  # The compiled units, whose executables are the objects llvm-cov reads.
  units,
  # The resolution, which names every package that is not a member.
  resolution,
  members,
  # Further regular expressions for files to leave out, as cargo-llvm-cov's
  # `--ignore-filename-regex`.
  ignore ? [],
}: let
  # Members show workspace-relative paths, because their sources are remapped
  # to those. The standard library's are absolute, and every other package's
  # start with `name-version/`.
  dependencies = lib.subtractLists members (lib.attrNames resolution.target ++ lib.attrNames resolution.host);
  # Doctest harnesses are compiled from standard input, which shows as
  # `<anon>`.
  ignored = lib.concatStringsSep "|" (
    [
      "^/"
      "^<anon>$"
    ]
    ++ map (key: "^${lib.escapeRegex key}/") dependencies
    ++ ignore
  );
in
  toolchain.host.pkgs.runCommand "${name}-coverage"
  {
    inherit runs units;
  }
  ''
    export PATH=${toolchain.llvmTools}:$PATH
    if ! command -v llvm-profdata > /dev/null; then
      echo "cargo-nix: coverage needs llvm-profdata from the toolchain's LLVM. Give the toolchain \`llvmTools\`, or add the \`llvm-tools\` component to the rustc bundle." >&2
      exit 1
    fi

    profiles=()
    for run in $runs; do
      if [[ -d $run/profiles ]]; then
        profiles+=("$run"/profiles/*.profraw)
      fi
    done

    objects=()
    for unit in $units; do
      while IFS= read -r object; do
        objects+=(-object "$object")
      done < <(find -L "$unit" -type f -perm -u+x)
    done

    mkdir $out
    llvm-profdata merge -sparse "''${profiles[@]}" -o merged.profdata
    # Coverage data names a file relative to where rustc ran, which was the
    # build directory, so the export leaves the path relative.
    llvm-cov export -format=lcov -instr-profile merged.profdata -compilation-dir=. \
      --ignore-filename-regex ${lib.escapeShellArg ignored} \
      "''${objects[@]:1}" > $out/lcov.info
  ''
