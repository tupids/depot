# Git sources: parsing Cargo.lock's form of one, fetching a repository at its
# commit, and vendoring the packages a lock takes from it.
{lib}: rec {
  # Lockfile v4 percent-encodes the query's values.
  # shortcut: decodes the characters branch and tag names use, a rarer one
  # stays encoded.
  decode = lib.replaceStrings ["%2F" "%2B" "%23" "%3D" "%26" "%25"] ["/" "+" "#" "=" "&" "%"];

  # `git+<url>?<kind>=<name>#<commit>`, as Cargo.lock writes a git source.
  parse = source: let
    git = lib.removePrefix "git+" source;
    beforeCommit = lib.head (lib.splitString "#" git);
    parts = lib.splitString "?" beforeCommit;
  in {
    url = lib.head parts;
    rev = lib.last (lib.splitString "#" git);
    query = lib.listToAttrs (map (pair: let
      sides = lib.splitString "=" pair;
    in
      lib.nameValuePair (lib.head sides) (decode (lib.concatStringsSep "=" (lib.tail sides))))
    (lib.optionals (lib.length parts > 1) (lib.splitString "&" (lib.elemAt parts 1))));
  };

  # A repository at its commit, fetched while Nix evaluates, for where its
  # hash is not known yet. Nix fetches the commit directly, whichever branch it
  # is on.
  checkout = {
    url,
    rev,
  }:
    fetchGit {
      inherit url rev;
      submodules = true;
    };

  # A repository at its commit with its hash known, fetched as a build step so
  # evaluation does not wait on git. The hash is the one `checkout` gives, and
  # both fetch the same files.
  fetch = pkgs: {
    url,
    rev,
    narHash,
  }:
    pkgs.fetchgit {
      inherit url rev;
      hash = narHash;
      fetchSubmodules = true;
    };

  # One repository at one commit, for the packages a Cargo.lock takes from it.
  # cargo itself finds where each one is, and each is copied out with its
  # manifest filled with what it inherits from the repository's workspace,
  # since cargo then reads it on its own.
  repository = pkgs: let
    replaceWorkspaceValues = pkgs.writers.writePython3 "replace-workspace-values" {
      libraries = [
        pkgs.python3Packages.tomli
        pkgs.python3Packages.tomli-w
      ];
      flakeIgnore = [
        "E501"
        "W503"
      ];
    } (builtins.readFile ./replace-workspace-values.py);
  in
    listed: let
      # The same commit can be locked through several sources, such as with and
      # without `?rev=`, which list the same packages.
      members = lib.attrValues (lib.listToAttrs (map (package: lib.nameValuePair "${package.name}-${package.version}" package) listed));
      source = parse (lib.head members).source;
      tree = checkout {inherit (source) url rev;};
      wanted = map (package: "${package.name} ${package.version}") members;

      locations =
        pkgs.runCommand "${lib.last (lib.splitString "/" source.url)}-${lib.substring 0 7 source.rev}-locations" {
          nativeBuildInputs = [
            pkgs.cargo
            pkgs.jq
          ];
          inherit wanted;
          __structuredAttrs = true;
        } ''
          export CARGO_HOME=$TMPDIR/cargo
          tree=${tree}
          relative() {
            local path=''${1#"$tree"}
            path=''${path#/}
            echo "''${path:-.}"
          }

          echo '{}' > locations.json
          for entry in "''${wanted[@]}"; do
            name=''${entry% *}
            version=''${entry#* }
            manifest=
            # The repository's own workspace, then any manifest in it, as cargo
            # and importCargoLock look for a git package.
            for candidate in "$tree/Cargo.toml" $(find "$tree" -name Cargo.toml -not -path '*/target/*' | sort); do
              [[ -f $candidate ]] || continue
              found=$(cargo metadata --format-version 1 --no-deps --offline --manifest-path "$candidate" 2>/dev/null || true)
              manifest=$(jq -r --arg name "$name" --arg version "$version" \
                '.packages[]? | select(.name == $name and .version == $version) | .manifest_path' <<< "$found" | head -1)
              if [[ -n $manifest ]]; then
                workspace=$(jq -r .workspace_root <<< "$found")
                break
              fi
            done

            if [[ -z $manifest ]]; then
              echo "${source.url} at ${source.rev} has no package $name $version" >&2
              exit 1
            fi

            jq --arg key "$name-$version" --arg subdir "$(relative "$(dirname "$manifest")")" --arg workspace "$(relative "$workspace")" \
              '. + {($key): {subdir: $subdir, workspace: $workspace}}' locations.json > next.json
            mv next.json locations.json
          done

          cp locations.json $out
        '';

      crateOf = package:
        pkgs.runCommand "${package.name}-${package.version}-vendored" {
          nativeBuildInputs = [pkgs.jq];
        } ''
          key=${lib.escapeShellArg "${package.name}-${package.version}"}
          subdir=$(jq -r --arg key "$key" '.[$key].subdir' ${locations})
          workspace=$(jq -r --arg key "$key" '.[$key].workspace' ${locations})
          cp -rL ${tree}/"$subdir" $out
          chmod -R u+w $out
          if grep -q workspace $out/Cargo.toml; then
            ${replaceWorkspaceValues} $out/Cargo.toml ${tree}/"$workspace"/Cargo.toml
          fi

          # Cargo checks nothing for a package without a checksum, as a git
          # package in Cargo.lock has none.
          printf '{"files":{},"package":null}' > $out/.cargo-checksum.json
        '';
    in {
      inherit source locations;
      checkout = tree;
      crates = lib.listToAttrs (map (package: lib.nameValuePair "${package.name}-${package.version}" (crateOf package)) members);
    };
}
