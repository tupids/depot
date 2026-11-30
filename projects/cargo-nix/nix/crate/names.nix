# Names cargo derives from package and target names, shared by the crate and
# workspace code.
{lib}: rec {
  crateName = lib.replaceStrings ["-"] ["_"];

  # Cargo gives integration tests and benches a scratch directory through
  # CARGO_TARGET_TMPDIR, read at compile time. It must be a fixed, writable
  # path, which rules out the store.
  targetTmpdir = "/tmp/cargo-target-tmp";
  envName = name: lib.toUpper (crateName name);

  targetOfKind = kind: package: lib.findFirst (target: target.kind == kind) null package.targets;
  libTarget = targetOfKind "lib";
}
