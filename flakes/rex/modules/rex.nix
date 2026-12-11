# The area's Home Manager module: the vendor `programs.rex`/`services.rex`
# module plus the two pieces the vendor leaves to `rex skill setup` and a
# manual app download.
#
# `programs.rex.enable` still installs the CLI, the xterm-rex terminfo entry,
# and the ssh guard, and `services.rex.enable` still runs the personal server
# (systemd only). On top of that:
#
# - `programs.rex.skill` delivers the agent skill stub the pinned CLI stamps
#   out, at ~/.agents/skills/rex, where Pi, OpenCode, and Codex look for it.
# - `programs.rex.app` installs the macOS app bundle the area packages
#   (~/Applications/Home Manager Apps/Rex.app). aarch64-darwin only.
#
# One owner per file: with `skill` on, home-manager owns the stub, so do not
# also run `rex skill setup` (it would try to rewrite the read-only link once
# a future CLI changes the stub, and it edits the Claude/Codex hook settings).
{ rex, self }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  inherit (lib)
    mkEnableOption
    mkOption
    types
    ;

  cfg = config.programs.rex;
  system = pkgs.stdenv.hostPlatform.system;
  areaPackages = self.packages.${system} or { };
in
{
  imports = [ rex.homeManagerModules.default ];

  options.programs.rex.skill = {
    enable = mkEnableOption "the Rex agent skill stub in ~/.agents/skills/rex" // {
      default = true;
    };
  };

  options.programs.rex.app = {
    enable = mkOption {
      type = types.bool;
      default = false;
      description = ''
        Install the Rex macOS app bundle. Rex's app is what runs the server on
        macOS, so this is the counterpart of `services.rex` on Linux. Only
        available on aarch64-darwin, the one macOS system Rex publishes.
      '';
    };
  };

  config = {
    assertions = [
      {
        assertion =
          cfg.app.enable -> (pkgs.stdenv.hostPlatform.isDarwin && pkgs.stdenv.hostPlatform.isAarch64);
        message = ''
          programs.rex.app: the Rex app bundle is only published for
          aarch64-darwin; this host is ${system}. Leave programs.rex.app off and
          use services.rex (systemd) on Linux.
        '';
      }
    ];

    home.file.".agents/skills/rex/SKILL.md" = lib.mkIf (cfg.enable && cfg.skill.enable) {
      source = "${areaPackages.rex-skill}/SKILL.md";
    };

    home.packages = lib.mkIf cfg.app.enable [ areaPackages.rex-app ];
  };
}
