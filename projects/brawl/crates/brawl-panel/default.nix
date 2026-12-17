# The panel: the crate's WebAssembly, its styles and its page, bundled into one folder of files.
{
  pkgs,
  # The cargo-nix workspace for wasm32-unknown-unknown.
  wasm,
}: let
  inherit (pkgs) lib;
  fs = lib.fileset;

  # Has to be the version of the wasm-bindgen crate in Cargo.lock.
  wasm-bindgen-cli = pkgs.wasm-bindgen-cli_0_2_130;

  # Everything but the Rust. stylance reads the crate's manifest and the .module.scss files of
  # its components.
  assets = [
    ./Cargo.toml
    ./package.json
    ./bun.lock
    ./rspack.config.ts
    ./tsconfig.json
    ./page.html
    ./glue
    ./main.scss
    ./_theme.scss
    ./base.scss
    (fs.fileFilter (file: lib.hasSuffix ".module.scss" file.name) ./src)
  ];

  tools = [
    wasm-bindgen-cli
    pkgs.binaryen
    pkgs.bun
    pkgs.stylance-cli
    pkgs.dart-sass
  ];

  # Shared by the nix build and dev. Run in brawl's folder. `generated` and `work` are full
  # paths, and the glue imports from `generated`.
  generate = {
    module,
    generated,
    work,
    optimise ? false,
  }: ''
    rm -rf "${generated}" "${work}"
    mkdir -p "${generated}" "${work}"
    wasm-bindgen --target web --out-dir "${generated}" --out-name panel "${module}"
    ${lib.optionalString optimise ''
      wasm-opt -Oz --strip-debug --strip-producers "${generated}/panel_bg.wasm" -o "${generated}/panel_bg.wasm"
    ''}
    stylance crates/brawl-panel --output-dir "${work}"
    (
      cd crates/brawl-panel
      sass --load-path . --load-path "${work}" main.scss "${generated}/main.css"
    )
  '';

  # Bun runs rspack, as the CLI's `#!/usr/bin/env node` is missing in the sandbox. Both run in
  # the crate's folder.
  rspack = "bun node_modules/@rspack/cli/bin/rspack.js";

  # rspack strips TypeScript's types without checking them, so tsc checks each project.
  typecheck = project: "bun node_modules/typescript/bin/tsc -p ${project}";

  # Nothing can be fetched while the page builds. After a bun.lock change, set the hash to ""
  # and build this to be told the new one.
  # bun only installs the native bindings of the machine it runs on, such as rspack's. Naming
  # both architectures gives one output, and one hash, that works on either.
  nodeModules = pkgs.stdenvNoCC.mkDerivation {
    name = "brawl-panel-node-modules";
    src = fs.toSource {
      root = ./.;
      fileset = fs.unions [
        ./package.json
        ./bun.lock
      ];
    };
    nativeBuildInputs = [pkgs.bun];
    dontConfigure = true;
    dontFixup = true;
    buildPhase = ''
      export HOME=$TMPDIR SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt
      bun install --frozen-lockfile --no-progress --ignore-scripts --os=linux --cpu=x64 --cpu=arm64
    '';
    # In a folder of that name, as bun finds a package's dependencies by following the link to
    # it and looking for one.
    installPhase = "mkdir $out && cp -r node_modules $out/";
    outputHashMode = "recursive";
    outputHashAlgo = "sha256";
    outputHash = "sha256-8iKGqPxbLkDrk+68QkmsQ+s2bi6yeCZMfz0rXEdgDm0=";
  };

  panel =
    pkgs.runCommand "brawl-panel"
    {
      nativeBuildInputs = tools ++ [pkgs.brotli pkgs.zstd];
      # Rooted at brawl's folder, as `generate` runs from there.
      src = fs.toSource {
        root = ../..;
        fileset = fs.unions assets;
      };
    }
    ''
      export HOME=$TMPDIR
      cp -r --no-preserve=mode $src/. .
      root=$PWD
      ${generate {
        module = "${wasm.build {package = "brawl-panel";}}/bin/brawl-panel.wasm";
        generated = "$root/crates/brawl-panel/generated";
        work = "$TMPDIR/styles";
        optimise = true;
      }}
      cd crates/brawl-panel
      ln -s ${nodeModules}/node_modules node_modules
      ${typecheck "glue"}
      ${rspack} build -o "$out"

      # Each file also in the encodings a web server can hand out as they are.
      find $out -type f \( -name '*.wasm' -o -name '*.js' -o -name '*.css' -o -name '*.html' \) \
        -exec gzip -9 -k {} \; \
        -exec brotli -q 11 -k {} \; \
        -exec zstd -19 -q -k {} \;
    '';
in {
  packages = {inherit panel;};

  checks = {
    clippy-panel = wasm.clippy {package = "brawl-panel";};

    # bun.lock has to match package.json. `nodeModules` cannot tell, as nix does not build it
    # again while it has an output with its hash.
    bun-lock =
      pkgs.runCommand "brawl-bun-lock"
      {
        nativeBuildInputs = [pkgs.bun];
        inherit (nodeModules) src;
      }
      ''
        export HOME=$TMPDIR
        cp --no-preserve=mode $src/* .
        bun install --frozen-lockfile --lockfile-only || {
          echo "crates/brawl-panel/bun.lock does not match package.json. Run bun install and commit the result." >&2
          exit 1
        }
        mkdir -p $out
      '';

    typescript =
      pkgs.runCommand "brawl-typescript"
      {
        nativeBuildInputs = [pkgs.bun];
        src = fs.toSource {
          root = ./.;
          fileset = fs.unions [
            ./package.json
            ./tsconfig.json
            ./rspack.config.ts
          ];
        };
      }
      ''
        export HOME=$TMPDIR
        cp -r --no-preserve=mode $src/. .
        ln -s ${nodeModules}/node_modules node_modules
        ${typecheck "."}
        mkdir -p $out
      '';
  };

  # The programs the dev processes run.
  inherit tools;

  # The panel's dev processes. The argument is the helpers of nix/dev.nix.
  dev = {
    step,
    built,
    out,
    linked,
    watched,
    started,
    completed,
    ports,
    ...
  }:
    built "panel" {
      command = ''
        cargo build --target wasm32-unknown-unknown --target-dir target/dev/panel -p brawl-panel
        [ -e crates/brawl-panel/node_modules ] || (cd crates/brawl-panel && bun install --frozen-lockfile)
        ${generate {
          module = "target/dev/panel/wasm32-unknown-unknown/debug/brawl-panel.wasm";
          generated = "$DEV_ROOT/target/dev/tmp/panel/generated";
          work = "$DEV_ROOT/target/dev/tmp/panel/styles";
        }}
      '';
      from = "target/dev/tmp/panel/generated";
      to = out "panel";
      sources = watched "brawl-panel";
    }
    // {
      panel-setup = {
        command = step "panel-setup" (linked (out "panel") "crates/brawl-panel/generated");

        depends_on.panel-build = completed;
      };

      # rspack loads the page again when `panel-build` leaves a new build. It serves on
      # `localhost` so that the link it prints is the address the server lets a page connect
      # from. A page opened at 127.0.0.1 would be turned away.
      panel = {
        command = step "panel" ''
          cd crates/brawl-panel
          exec ${rspack} serve --host localhost --port "${ports.panel}" \
            --env proxy="http://127.0.0.1:${ports.server}"
        '';

        depends_on = {
          panel-setup = completed;
          server = started;
        };
      };
    };
}
