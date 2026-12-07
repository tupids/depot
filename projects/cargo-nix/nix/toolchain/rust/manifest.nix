# One Rust release from rust-overlay's manifests: the URL and hash of each of
# its components for each platform. rust-overlay keeps them compressed, with
# platforms and renames as indices into tables of their own, as its
# lib/manifests.nix reads them.
{lib}: manifests: let
  inherit (builtins) elemAt isString match;

  platforms = import "${manifests}/targets.nix" // {_ = "*";};
  renameTables = import "${manifests}/renames.nix";
  profileTables = import "${manifests}/profiles.nix";
  dist = "https://static.rust-lang.org/dist";

  decode = channel: raw: let
    inherit (raw) v d;
    components = lib.mapAttrs (name: hashes: let
      file = lib.removeSuffix "-preview" name;
      # Stable releases name their files by version, beta and nightly by
      # channel, unless the manifest gives the version.
      urlVersion =
        hashes.u or (
          if channel == "stable"
          then v
          else channel
        );
      # A hash can be a platform's index instead, to share that platform's
      # file.
      resolved = lib.mapAttrs' (index: hash: let
        platform = platforms.${index};
      in
        lib.nameValuePair platform (
          if isString hash
          then {
            url = "${dist}/${d}/${file}-${urlVersion}${lib.optionalString (platform != "*") "-${platform}"}.tar.xz";
            hash = "sha256-${hash}";
          }
          else resolved.${platforms."_${toString hash}"}
        )) (removeAttrs hashes ["u"]);
    in
      resolved) (removeAttrs raw ["v" "d" "r" "p" "rust"]);
  in {
    version =
      if channel == "stable"
      then v
      else "${v}-${d}";
    inherit components;
    # rust-toolchain.toml names some components without the `-preview`
    # their files had in older releases.
    renames = elemAt renameTables raw.r;
    profiles = lib.optionalAttrs (raw ? p) (elemAt profileTables raw.p);
  };

  setOf = channel: import "${manifests}/${channel}";
in
  # A rustup channel: `stable`, `beta` or `nightly`, a date after `beta` or
  # `nightly`, or a version, whole or as `major.minor` for its latest patch.
  channel: let
    dated = match "(stable|beta|nightly)(-([0-9]{4}-[0-9]{2}-[0-9]{2}))?" channel;
    numbered = match "([0-9]+)\\.([0-9]+)(\\.[0-9]+)?" channel;
    stable = setOf "stable";
    missing = throw "cargo-nix: rust-overlay's manifests have no Rust release for the channel `${channel}`. A newer rust-overlay may have it.";
  in
    if dated != null
    then let
      name = elemAt dated 0;
      set = setOf name;
      key =
        if elemAt dated 2 == null
        then set.latest
        else elemAt dated 2;
    in
      decode name (set.${key} or missing)
    else if numbered != null && elemAt numbered 2 != null
    then decode "stable" (stable.${channel} or missing)
    else if numbered != null
    then let
      patches = lib.filter (version: lib.hasPrefix "${channel}." version) (lib.attrNames (removeAttrs stable ["latest"]));
    in
      if patches == []
      then missing
      else decode "stable" stable.${lib.last (lib.sort lib.versionOlder patches)}
    else throw "cargo-nix: `${channel}` is not a channel cargo-nix reads. It takes `stable`, `beta`, `nightly`, either of the last two with a date such as `nightly-2026-11-01`, or a version such as `1.100.0` or `1.100`."
