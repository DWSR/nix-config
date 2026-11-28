{
  config,
  lib,
  pkgs,
  ...
}:
let
  inherit (lib) mkEnableOption mkOption types;

  cfg = config.macBuilder.tailscale;

  tailscaleAuth = pkgs.callPackage ../scripts/mac-builder-tailscale-auth.nix { };
  authArgs = [
    "${tailscaleAuth}/bin/mac-builder-tailscale-auth"
    "--auth-key-file"
    cfg.credentialPath
    "--hostname"
    cfg.hostname
    "--tag"
    cfg.tag
    "--tailscale"
    (lib.getExe config.services.tailscale.package)
  ];
in
{
  options.macBuilder.tailscale = {
    enable = mkEnableOption "the mac builder Tailscale OAuth auth daemon";

    hostname = mkOption {
      type = types.str;
      default = "mac-builder";
      description = "Tailnet node name the builder enrolls as.";
    };

    tag = mkOption {
      type = types.str;
      default = "tag:nix-remote-builder";
      description = "Tailnet tag the builder OAuth client may assign.";
    };

    credentialPath = mkOption {
      type = types.str;
      default = "/run/secrets/builder-tailscale-oauth-secret";
      description = "Runtime path of the OAuth credential file.";
    };
  };

  config = lib.mkIf cfg.enable {
    services.tailscale.enable = true;

    launchd.daemons.tailscaled.serviceConfig.Label = lib.mkForce "com.tailscale.tailscaled";

    launchd.daemons.mac-builder-tailscale-auth = {
      serviceConfig = {
        Label = "mac-builder-tailscale-auth";
        ProgramArguments = [
          "/bin/sh"
          "-c"
          "/bin/wait4path /nix/store && exec \"$@\""
          "mac-builder-tailscale-auth"
        ]
        ++ authArgs;
        RunAtLoad = true;
        KeepAlive = true;
        ThrottleInterval = 30;
        ProcessType = "Background";
        StandardOutPath = "/var/log/mac-builder-tailscale-auth.log";
        StandardErrorPath = "/var/log/mac-builder-tailscale-auth.err";
      };
    };
  };
}
