# What omicron's crates need to build: tokio's unstable APIs, the files some
# crates read from elsewhere in the repository, system libraries for its -sys
# crates, and git history for dns-server's build script.
src: {
  pkgs,
  lib,
  ...
}: let
  # A crate that reads files outside its own directory gets its own files and
  # exactly those paths, laid out as in the repository. Only that crate then
  # depends on them.
  root = /. + builtins.unsafeDiscardStringContext "${src}";
  reading = paths: {base, ...}: {
    src = lib.fileset.unions ([(lib.fileset.fromSource base.src)] ++ map (path: root + "/${path}") paths);
  };

  # Omicron's .cargo/config.toml turns tokio_unstable on for every crate. Only
  # tokio and the crate that requires it need it.
  tokioUnstable.default.rustflags = ["--cfg" "tokio_unstable"];

  # dns-server's build script reads an older OpenAPI document from git history,
  # running `git cat-file blob <commit>:<path>` for the commit and path its
  # .gitstub file names, in a repository root with a `.git`. This stands in for
  # git, answering from omicron fetched at that commit.
  stubCommit = "eab2e66042c4f990495dd5af64d9b4be3a6f43ca";
  atStub = fetchGit {
    url = "https://github.com/oxidecomputer/omicron";
    rev = stubCommit;
  };
  git = pkgs.writeShellScript "git" ''
    if [[ "$1 $2" == "rev-parse --is-shallow-repository" ]]; then
      echo false
    elif [[ "$1 $2" == "cat-file blob" && "''${3%%:*}" == ${stubCommit} ]]; then
      exec cat ${atStub}/"''${3#*:}"
    else
      echo "git stand-in: cannot run git $*" >&2
      exit 1
    fi
  '';

  # The build script finds the repository root as its crate's parent, so the
  # crate is copied in beside the rest, which is linked. A source a build
  # produces is used whole, by every target.
  withGit = pkgs.runCommand "omicron-with-git" {} ''
    mkdir -p $out/.git
    for entry in ${src}/*; do
      ln -s "$entry" $out/
    done
    rm $out/dns-server
    cp -r ${src}/dns-server $out/dns-server
  '';

  # Generated clients read their OpenAPI documents.
  clients = lib.genAttrs [
    "bootstrap-agent-lockstep-client"
    "clickhouse-admin-keeper-client"
    "clickhouse-admin-server-client"
    "clickhouse-admin-single-client"
    "cockroach-admin-client"
    "dns-service-client"
    "gateway-client"
    "installinator-client"
    "nexus-client"
    "nexus-lockstep-client"
    "ntp-admin-client"
    "oxide-client"
    "oximeter-client"
    "repo-depot-client"
    "sled-agent-client"
    "wicketd-client"
    "wicketd-commission-client"
  ] (_: reading ["openapi"]);
in
  clients
  // {
    tokio = tokioUnstable;
    oxide-tokio-rt = tokioUnstable;

    clickhouse-admin-types-versions = reading ["clickhouse-admin/types" "oximeter/db/src/configs"];
    omicron-cockroach-admin = reading ["schema/crdb"];
    ch-dev = reading ["oximeter/db"];
    # Its build script and its code both read the SQL in its own schema/.
    oximeter-db = reading ["oximeter/db/schema"];
    wicket = reading ["wicket/banners" "wicket/src/cli/rack_setup/config_template.toml"];
    omicron-nexus = reading ["tools/pins.toml"];
    nexus-config = reading ["nexus/examples" "schema/deployment-config.json" "smf/nexus"];
    nexus-db-model = reading ["schema/crdb"];
    nexus-test-utils = reading ["nexus/examples"];
    nexus-auth = reading ["nexus/auth/src/authz/omicron.polar"];
    nexus-inventory = reading ["nexus/inventory/example-data"];
    end-to-end-tests = reading ["smf/sled-agent/non-gimlet/config-rss.toml"];
    omicron-test-utils = reading ["schema/crdb" "tools/cockroachdb_version"];
    omicron-sled-agent = reading ["schema" "smf/sled-agent"];
    sled-agent-rack-setup = reading ["smf/sled-agent"];
    # Its schema module names `../oximeter/schema` from its own directory.
    oximeter-types = reading ["oximeter/oximeter/schema"];

    # Its derive emits code in HashMap order, which differs between compiles,
    # so the two pipelined compiles of a crate using it would not match.
    ingot-macros = {base, ...}: {
      src = pkgs.applyPatches {
        name = "ingot-macros-deterministic";
        inherit (base) src;
        patches = [./ingot-macros-deterministic.patch];
      };
    };

    # api_description emits its tags in HashMap order, which differs between
    # compiles. The patch sorts them. It applies to every version omicron uses.
    dropshot_endpoint = {base, ...}: {
      src = pkgs.applyPatches {
        name = "dropshot-endpoint-sorted-tags";
        inherit (base) src;
        patches = [./dropshot-endpoint-sorted-tags.patch];
      };
    };

    # use_timeseries! writes the time it runs into the code, so every compile
    # differs. The patch takes SOURCE_DATE_EPOCH instead, which nixpkgs sets.
    oximeter-schema = {base, ...}: {
      src = pkgs.applyPatches {
        name = "oximeter-schema-reproducible";
        inherit (base) src;
        patches = [./oximeter-schema-reproducible.patch];
      };
    };

    # Without PQ_LIB_DIR its build script links libpq with no path to it.
    pq-sys.buildScript.run.env.PQ_LIB_DIR = "${pkgs.libpq}/lib";

    openssl-sys.buildScript.run = {
      nativeBuildInputs = [pkgs.buildPackages.pkg-config];
      buildInputs = [pkgs.openssl];
    };

    # samael's build script asks xmlsec1-config for its flags, writes bindings
    # with bindgen, and links xmlsec1 with libxml2 and OpenSSL.
    samael.buildScript.run = {
      nativeBuildInputs = [
        pkgs.buildPackages.pkg-config
        pkgs.xmlsec.dev
        pkgs.rustPlatform.bindgenHook
      ];
      buildInputs = [
        pkgs.xmlsec
        pkgs.libxml2
        pkgs.libxslt
        pkgs.openssl
      ];
      # xmlsec1.pc links -lltdl without naming libtool's directory, so the
      # crates that link samael would not find it.
      overrideAttrs = _: {
        postBuild = ''
          echo "cargo:rustc-link-search=native=${pkgs.libtool.lib}/lib" >> "$out/output"
        '';
      };
    };

    libxml.buildScript.run = {
      nativeBuildInputs = [pkgs.buildPackages.pkg-config];
      buildInputs = [pkgs.libxml2];
    };

    dns-server = {
      src = "${withGit}/dns-server";
      buildScript.run.env.GIT = "${git}";
    };
  }
