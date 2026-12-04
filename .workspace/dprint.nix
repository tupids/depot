# The plugins are loaded from nix so that formatting downloads nothing.
{
  pkgs,
  # A plugin is a nixpkgs `dprint-plugins` package, a `.wasm` file such as an npins url pin, or
  # `{ name; version; zip; }` for a process plugin such as dprint-plugin-exec.
  plugins,
  # Programs the exec plugin runs.
  path ? [],
}: let
  inherit (pkgs) lib;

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
in
  # A module's `formatter`. dprint finds its config in the folder it runs in.
  run "fmt"
