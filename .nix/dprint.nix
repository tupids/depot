# The plugins are loaded from nix so that formatting downloads nothing.
{
  pkgs,
  src,
  # The first of the names dprint looks for, in its own order.
  config ?
    pkgs.lib.findFirst builtins.pathExists
    (throw "mkDprint: ${toString src} has no dprint.json, dprint.jsonc, .dprint.json or .dprint.jsonc")
    (map (file: src + "/${file}") ["dprint.json" "dprint.jsonc" ".dprint.json" ".dprint.jsonc"]),
  # A plugin is a nixpkgs `dprint-plugins` package, a `.wasm` file such as an npins url pin, or
  # `{ name; version; zip; }` for a process plugin such as dprint-plugin-exec.
  plugins,
  # Programs the exec plugin runs.
  path ? [],
}: let
  inherit (pkgs) lib;

  # The config is JSON with comments and trailing commas, which fromJSON rejects. Only whole-line
  # comments are taken out, so a comment after a value on the same line is not supported.
  settings = let
    lines = lib.filter (line: !lib.hasPrefix "//" (lib.trim line)) (lib.splitString "\n" (builtins.readFile config));
    json = lib.concatMapStrings (part:
      if builtins.isList part
      then builtins.head part
      else part) (builtins.split ",([[:space:]]*[]}])" (lib.concatStringsSep "\n" lines));
  in
    builtins.fromJSON json;

  # dprint's names for the platforms of a process plugin's manifest.
  platforms = {
    x86_64-linux = "linux-x86_64";
    aarch64-linux = "linux-aarch64";
    x86_64-darwin = "darwin-x86_64";
    aarch64-darwin = "darwin-aarch64";
  };

  # dprint recognises a wasm plugin by its `.wasm` extension after following symlinks, so a file
  # without it, such as an npins pin, is copied under that name. A process plugin is given as
  # `<manifest>@<the manifest's checksum>`, where the manifest names the zip and the zip's checksum.
  prepare = i: plugin:
    if lib.isDerivation plugin
    then ''
      echo "${plugin}/plugin.wasm" >> $out/args
    ''
    else if plugin ? zip
    then ''
      mkdir $out/${toString i}
      cp ${plugin.zip} $out/${toString i}/plugin.zip
      checksum=$(sha256sum ${plugin.zip} | cut -d' ' -f1)
      cat > $out/${toString i}/plugin.json <<EOF
      {"schemaVersion":2,"kind":"process","name":"${plugin.name}","version":"${plugin.version}","${platforms.${pkgs.stdenv.hostPlatform.system}}":{"reference":"./plugin.zip","checksum":"$checksum"}}
      EOF
      echo "$out/${toString i}/plugin.json@$(sha256sum $out/${toString i}/plugin.json | cut -d' ' -f1)" >> $out/args
    ''
    else ''
      cp ${plugin} $out/${toString i}.wasm
      echo "$out/${toString i}.wasm" >> $out/args
    '';

  prepared = pkgs.runCommand "dprint-plugins" {} ''
    mkdir $out
    touch $out/args
    ${lib.concatStrings (lib.imap0 prepare plugins)}
  '';

  # dprint takes `--plugins` only after a subcommand that formats, and the flag swallows every
  # argument after it, so it goes last.
  run = command:
    pkgs.writeShellScriptBin "dprint-${command}" ''
      export PATH=${lib.makeBinPath path}:$PATH
      mapfile -t plugins < ${prepared}/args
      exec ${pkgs.dprint}/bin/dprint ${command} "$@" --plugins "''${plugins[@]}"
    '';

  # `**/` is any number of folders and `*` stays within one. A pattern without a `/` matches at any
  # depth, as in gitignore, and everything below a matched folder matches with it.
  toRegex = pattern: let
    body = lib.removeSuffix "/" pattern;
    anywhere = !lib.hasInfix "/" body;
    # The wildcards become placeholders first, since escapeRegex escapes `*` as well.
    regex = builtins.replaceStrings ["@folders@" "@name@"] ["(.*/)?" "[^/]*"] (
      lib.escapeRegex (builtins.replaceStrings ["**/" "*"] ["@folders@" "@name@"] body)
    );
  in "${lib.optionalString anywhere "(.*/)?"}${regex}(/.*)?";

  configFile = lib.removePrefix "${toString src}/" (toString config);
  includes = map toRegex (settings.includes or []);
  excludes = map toRegex (settings.excludes or []);
  matches = regexes: relative: lib.any (regex: builtins.match regex relative != null) regexes;

  # Reading the config first fails clearly when there is none, even for a source with no files.
  sources = builtins.seq settings lib.cleanSourceWith {
    inherit src;
    name = "dprint-source";
    # The config stays, since dprint check reads it there. Folders stay unless excluded, so that
    # the files below them can match `includes`.
    filter = path: type: let
      relative = lib.removePrefix "${toString src}/" (toString path);
    in
      relative
      == configFile
      || !matches excludes relative
      && (includes == [] || type == "directory" || matches includes relative);
  };
in {
  fmt = run "fmt";

  check = pkgs.runCommand "dprint-check" {} ''
    cd ${sources}
    DPRINT_CACHE_DIR=$TMPDIR ${run "check"}/bin/dprint-check
    touch $out
  '';
}
