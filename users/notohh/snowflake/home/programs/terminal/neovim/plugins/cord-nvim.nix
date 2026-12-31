{ inputs, pkgs, ... }:
{
  vim.presence.cord-nvim = {
    enable = true;
    setupOpts = {
      variables = true;
      editor.tooltip = "🌧️";
      display = {
        view = "full";
      };
      text = {
        editing = "Editing \${filename} \${cursor_line}:\${cursor_char}";
        viewing = "Viewing \${filename}";
        workspace = "In \${workspace}";
      };
      idle = {
        enabled = false;
      };
      advanced.plugin.cursor_update = "on_move";
    };
  };

  # nvf builds cord 2.3.29 from source, and rustc 1.100 rejects that release. This adds the fix from
  # https://github.com/vyfor/cord.nvim/pull/365 to nvf's build. It can go once nvf pins a cord
  # release that has the fix.
  vim.pluginOverrides.cord-nvim =
    inputs.self.packages.${pkgs.stdenv.hostPlatform.system}.cord-nvim.override
      (old: {
        rustPlatform = old.rustPlatform // {
          buildRustPackage =
            args:
            old.rustPlatform.buildRustPackage (
              args
              // {
                patches = [
                  (pkgs.fetchpatch {
                    url = "https://github.com/vyfor/cord.nvim/commit/f76c0b5673ce4ef32bf8ca52974ae7f3a98b6948.patch";
                    hash = "sha256-L0Fy1ZQ5i9CxlpkzCdYLd994RkMMA0vY/mzcMat6diU=";
                  })
                ];
              }
            );
        };
      });
}
