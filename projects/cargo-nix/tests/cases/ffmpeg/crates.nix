# ffmpeg-sys-next finds ffmpeg through pkg-config and writes its bindings
# with bindgen, which needs libclang. Its 9.x releases are for ffmpeg 9.
{pkgs, ...}: {
  ffmpeg-sys-next.buildScript.run = {
    # The hook gives bindgen libclang and the C library's headers.
    nativeBuildInputs = [
      pkgs.pkg-config
      pkgs.rustPlatform.bindgenHook
    ];
    buildInputs = [pkgs.ffmpeg];
  };
}
