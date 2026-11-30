# Runs the compiler for a pipelined library, reading the files it reports as
# they are written. With `metadataOnly`, it is stopped once the metadata is.
{
  lib,
  metadataOnly,
}: ''
  mkfifo messages
  env "''${binaryVariables[@]}" "$driver" "''${rustcArgs[@]}" --error-format=json --json=artifacts 2> messages &
  compiler=$!
  written=
  while IFS= read -r message; do
    if [[ $message == *'"artifact":"'*'.rmeta"'* ]]; then
      written=1
      ${lib.optionalString metadataOnly ''
    kill "$compiler"
    break
  ''}
    fi

    if [[ $message == *'"rendered":"'* ]]; then
      message=''${message##*\"rendered\":\"}
      message=''${message%\"\}}
      printf '%b' "''${message//\\\"/\"}" >&2
    fi
  done < messages

  ${
    if metadataOnly
    then ''
      wait "$compiler" || true
      if [[ -z $written ]]; then
        echo "rustc ended without writing metadata" >&2
        exit 1
      fi

      # Stopping rustc leaves its temporary directory behind, under a random
      # name, which would make the output differ between builds.
      find "$out/lib" -mindepth 1 -maxdepth 1 ! \( -type f -name '*.rmeta' \) -exec rm -rf {} +
    ''
    else ''wait "$compiler"''
  }
''
