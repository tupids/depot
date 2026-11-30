# What a builder's default.nix gets as `bench`: the scripts its actions run.
# Every script takes the bench's work directory, where src is the source tree
# and salt the bench's salt, and writes what it measures to report/: a file
# holding a number, or a list with one entry per line. A Nix action also takes
# the action's name, to evaluate its derivation through the flake's lib.build.
{
  pkgs,
  cargo-nix,
  project,
  builder,
}: let
  inherit (pkgs) lib;
  system = pkgs.stdenv.hostPlatform.system;

  script = name: runtimeInputs: text:
    lib.getExe (pkgs.writeShellApplication {
      name = "${project}-${builder}-${name}";
      runtimeInputs = runtimeInputs ++ [pkgs.git pkgs.jq];
      text =
        ''
          work=$1
          mkdir -p "$work/report"
        ''
        + text;
    });

  # The action's derivation, built with the bench's salted rustc, as
  # { build; rustc; }. A git+file reference, since getFlake of a plain path
  # copies only bench/, and the flake imports ../nix/lib.nix.
  expression = ''
    action=$2
    salt=$(cat "$work/salt")
    expression="(builtins.getFlake \"git+file://$(git rev-parse --show-toplevel)?dir=bench\").lib.${system}.build {
      project = \"${project}\"; builder = \"${builder}\"; action = \"$action\";
      src = $work/src; salt = \"$salt\"; }"
  '';

  # Evaluator statistics, from NIX_SHOW_STATS. The client's CPU time is the
  # evaluation, since the daemon does any building.
  stats = ''
    export NIX_SHOW_STATS=1 NIX_SHOW_STATS_PATH="$work/stats.json"
  '';
  reportStats = ''
    jq .cpuTime "$work/stats.json" > "$work/report/eval"
    jq '.gc.totalBytes / 1048576' "$work/stats.json" > "$work/report/evalAllocMiB"
    jq '.gc.heapSize / 1048576' "$work/stats.json" > "$work/report/evalHeapMiB"
  '';

  nixAction = build: script: {
    derivation = build;
    inherit script;
  };
in {
  # Everything a Nix build needs that the salt leaves alone: what evaluation
  # fetches, such as git dependencies, then the crate sources, vendor
  # directories, toolchain and native libraries of the derivations that
  # compile Rust. After it the other actions need no network.
  nixFetchDeps = arguments: let
    generate = arguments.generate or null;
  in
    nixAction arguments.derivation (script "fetch-deps" [] (lib.optionalString (generate != null) ''
        ${generate} "$work"
      ''
      + expression
      + ''
        drvs=$(nix eval --raw --impure --no-eval-cache --expr "let result = $expression; in \"\''${result.build.drvPath} \''${result.rustc.drvPath}\"")
        read -r build rustc <<< "$drvs"
        nix-store --realise "$rustc"
        salted=$(nix-store --query --referrers-closure "$rustc" | sort)
        inputs=$(comm -12 <(nix-store --query --requisites "$build" | sort) <(echo "$salted") |
          xargs nix-store --query --references | { grep '\.drv$' || true; } | sort -u | comm -23 - <(echo "$salted"))
        if [[ -n $inputs ]]; then
          echo "$inputs" | xargs nix-store --realise
        fi
      ''));

  # Evaluates the derivation and writes its .drv files, building nothing.
  nixInstantiate = build:
    nixAction build (script "instantiate" [] (expression
      + stats
      + ''
        nix eval --offline --raw --impure --no-eval-cache --expr "($expression).build.drvPath"
        echo
      ''
      + reportStats));

  # One nix build, evaluation and build together. Nix's own log says which
  # derivations it built: each is a start event of activity type 105. The
  # cached ones are the build's other derivations that compile Rust, those
  # depending on the salted rustc, which is the one .drv holding the salt.
  # shortcut: the build's memory is not measured, since it runs in the daemon
  # outside the step's processes. Read the nix-daemon cgroup's memory.peak
  # once there is a way to reset it without root.
  nixBuild = build:
    nixAction build (script "build" [pkgs.findutils pkgs.gnugrep] (expression
      + stats
      + ''
        status=0
        nix build --offline --option substitute false --impure --no-link --json \
          --log-format internal-json -v --expr "($expression).build" > "$work/build.json" 2> "$work/nix.log" || status=$?
        sed -n 's/^@nix //p' "$work/nix.log" | jq -r 'select(.action == "msg") | .msg' >&2
        if [[ $status -ne 0 ]]; then
          exit "$status"
        fi

      ''
      + reportStats
      + ''
        sed -n 's/^@nix //p' "$work/nix.log" |
          jq -r 'select(.action == "start" and .type == 105) | .fields[0]' | sort > "$work/report/built"
        drv=$(jq -r '.[0].drvPath' "$work/build.json")
        requisites=$(nix-store --query --requisites "$drv" | grep '\.drv$' | sort)
        rustc=$(echo "$requisites" | { xargs grep -lF "$salt" || true; })
        comm -12 <(echo "$requisites") <(nix-store --query --referrers-closure "$rustc" | sort) |
          comm -23 - "$work/report/built" > "$work/report/cached"
      ''));

  # A command in the source tree, with these programs and variables, the
  # benchmarks' own CARGO_HOME, and the bench's target directory. Cargo's
  # Compiling lines are reported as what it built.
  shell = {
    runtimeInputs ? [],
    env ? {},
  }: command: {
    script = script "shell" runtimeInputs (lib.concatStrings (lib.mapAttrsToList (name: value: ''
          export ${name}=${lib.escapeShellArg value}
        '')
        env)
      + ''
        cd "$work/src"
        export CARGO_HOME=''${XDG_CACHE_HOME:-$HOME/.cache}/cargo-nix-bench/cargo-home
        export CARGO_TARGET_DIR=$work/target
        unset RUSTC_WRAPPER RUSTFLAGS
        ${command} 2>&1 | tee "$work/output"
        if grep -q '^ *Compiling ' "$work/output"; then
          sed -n 's/^ *Compiling //p' "$work/output" > "$work/report/built"
        fi
      '');
  };

  # Each rewrites $work/src/Cargo.nix with that builder's generator.
  generateCargoNix =
    script "generate-cargo-nix" [
      pkgs.cargo
      pkgs.rustc
      pkgs.gnutar
      pkgs.alejandra
      (import ../cargo-nix {
        inherit cargo-nix;
        toolchain = {inherit pkgs;};
      }).package.bins.cargo-nix
    ] ''
      cargo-nix --manifest-path "$work/src/Cargo.toml" --output "$work/src/Cargo.nix" --formatter "alejandra --quiet"
    '';
  generateCrate2nix =
    script "generate-crate2nix" [
      pkgs.cargo
      pkgs.rustc
      pkgs.crate2nix
    ] ''
      cd "$work/src"
      crate2nix generate
    '';
}
