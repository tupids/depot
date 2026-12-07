# The documentation book. The API reference is rendered from the library's
# doc comments by nixdoc and from its option declarations, so it is never
# stale and never checked in.
{
  pkgs,
  cargo-nix,
}: let
  inherit (pkgs) lib;

  # The options of the workspace module, the toolchain's among them, and of
  # one crate in `crates`, as nixpkgs renders option sets.
  optionSections = [
    {
      id = "workspace-options";
      title = "Workspace options";
      modules = [(import ../nix/options/workspace.nix {inherit lib cargo-nix;})];
      prefix = [];
    }
    {
      id = "crate-options";
      title = "Crate options";
      # A package with every kind of target, each named `<name>`, so the
      # rendered paths read `bin.<name>`.
      modules = [
        (import ../nix/options/crate.nix {inherit lib;} {
          targets = map (kind: {
            inherit kind;
            name = "<name>";
          }) ["lib" "custom-build" "bin" "test" "bench" "example"];
        })
      ];
      prefix = ["crates" "<name>"];
    }
  ];
  renderOptions = section: let
    inherit
      (lib.evalModules {
        inherit (section) modules prefix;
      })
      options
      ;
    markdown =
      (pkgs.nixosOptionsDoc {
        options = removeAttrs options ["_module"];
        transformOptions = option: option // {declarations = [];};
      })
      .optionsCommonMark;
  in ''
    echo
    echo "## ${section.title} {#${section.id}}"
    awk '/^```/ { fenced = !fenced } !fenced && /^#/ { $0 = "#" $0 } { print }' ${markdown}
  '';

  # Each section of the API reference, in reading order: the module and how a
  # reader calls what it holds.
  sections = [
    {
      id = "cfg-table";
      title = "Cfg table";
      file = ../nix/toolchain/default.nix;
      prefix = "cargo-nix.lib";
    }
    {
      id = "workspaces";
      title = "Workspaces";
      file = ../nix/workspaces.nix;
      prefix = "cargo-nix.lib";
    }
    {
      id = "generating";
      title = "Generating";
      file = ../nix/generating.nix;
      prefix = "cargo-nix.lib";
    }
    {
      id = "sources";
      title = "Sources";
      file = ../nix/sources.nix;
      prefix = "cargo-nix.lib";
    }
    {
      id = "workspace-methods";
      title = "Workspace methods";
      file = ../nix/workspace/methods.nix;
      prefix = "cargo";
    }
    {
      id = "commands";
      title = "Commands";
      file = ../nix/commands/default.nix;
      prefix = "cargo";
    }
    {
      id = "test-runners";
      title = "Test runners";
      file = ../nix/workspace/runners.nix;
      prefix = "cargo.runners";
    }
  ];

  # nixdoc names an entry `<prefix>.<category>.<name>`. An empty category
  # and the whole prefix give `cargo.build`. Its own first line is a heading
  # named after the category, which is replaced by the section title. Every
  # heading moves down a level to sit under it, outside code blocks, where a
  # `#` line is a comment.
  render = section: ''
    echo
    echo "## ${section.title} {#${section.id}}"
    nixdoc --file ${section.file} --prefix ${section.prefix} --category "" \
      --description "" --anchor-prefix "" | tail -n +2 \
      | awk '/^```/ { fenced = !fenced } !fenced && /^#/ { $0 = "#" $0 } { print }'
  '';

  catppuccin = pkgs.fetchurl {
    url = "https://github.com/catppuccin/mdBook/releases/download/v4.0.0/catppuccin.css";
    hash = "sha256-4IvmqQrfOSKcx6PAhGD5G7I44UN2596HECCFzzr/p/8=";
  };
in
  pkgs.runCommand "cargo-nix-docs"
  {
    nativeBuildInputs = [
      pkgs.mdbook
      pkgs.mdbook-mermaid
      pkgs.nixdoc
    ];
    src = lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.unions [
        ../CHANGELOG.md
        ../README.md
        ./book.toml
        ./src
      ];
    };
  }
  ''
    cp -r $src source
    chmod -R u+w source
    cd source
    {
      echo "# API Reference"
      ${lib.concatMapStrings render sections}
      ${lib.concatMapStrings renderOptions optionSections}
    } > docs/src/api-reference.md

    # mdBook's own page template, with its theme menu offering the four
    # Catppuccin flavours. https://github.com/catppuccin/mdBook
    mkdir -p docs/theme
    mdbook init --theme --title cargo-nix --ignore none template > /dev/null
    sed -e '/id="mdbook-theme-\(light\|rust\|coal\|navy\|ayu\)"/d' \
      -e '/id="mdbook-theme-default_theme"/a\
                            <li role="none"><button role="menuitem" class="theme" id="mdbook-theme-latte">Latte</button></li>\
                            <li role="none"><button role="menuitem" class="theme" id="mdbook-theme-frappe">Frappé</button></li>\
                            <li role="none"><button role="menuitem" class="theme" id="mdbook-theme-macchiato">Macchiato</button></li>\
                            <li role="none"><button role="menuitem" class="theme" id="mdbook-theme-mocha">Mocha</button></li>' \
      template/theme/index.hbs > docs/theme/index.hbs
    cp ${catppuccin} docs/theme/catppuccin.css

    # Renders ```mermaid blocks. Its script picks a light or dark diagram from
    # mdBook's own theme names, so it is given the Catppuccin ones.
    mdbook-mermaid install docs > /dev/null
    sed -i -e "s/\['ayu', 'navy', 'coal'\]/['frappe', 'macchiato', 'mocha']/" \
      -e "s/\['light', 'rust'\]/['latte']/" docs/mermaid-init.js
    grep -q "'mocha'" docs/mermaid-init.js
    mdbook build docs --dest-dir $out
  ''
