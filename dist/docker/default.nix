{
  lib,
  dockerTools,
  ffmpeg-headless,
  mailcap,
  tini,
  patchy,
}:

# Load it with `docker load < result`.
dockerTools.buildLayeredImage {
  name = "patchy";
  tag = "latest";
  contents = [
    # Thumbnails are made by running `ffmpeg` from PATH.
    ffmpeg-headless
    # Crystal reads /etc/mime.types to guess the type of a file.
    mailcap
    dockerTools.caCertificates
  ];
  fakeRootCommands = ''
    mkdir -p data patchy tmp
    chown 10000:10000 data
    chmod 1777 tmp
  '';
  config = {
    Entrypoint = [
      (lib.getExe tini)
      "--"
    ];
    Cmd = [ (lib.getExe patchy) ];
    User = "10000:10000";
    WorkingDir = "/patchy";
    ExposedPorts."8080/tcp" = { };
    Env = [
      "UPLOADER_STORAGE={files: /data/files, thumbnails: /data/thumbnails, db: /data/db/db.sqlite3}"
    ];
  };
}
