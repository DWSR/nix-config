{
  lib,
  ...
}:
let
  inherit (lib) mkOption types;
in
{
  options.linuxBuilder = {
    hostName = mkOption {
      type = types.str;
      default = "linux-builder";
      description = "Hostname and stable NixOS identity of the Linux builder guest.";
    };

    builderUser = mkOption {
      type = types.str;
      default = "builder";
      description = "Non-root account trusted for remote builds.";
    };

    authorizedKeysPath = mkOption {
      type = types.str;
      default = "/run/secrets/builder-authorized-keys";
      description = "Runtime path of the sops-rendered authorized public keys.";
    };

    hostKeyPath = mkOption {
      type = types.str;
      default = "/run/secrets/builder-ssh-host-key";
      description = "Runtime path of the sops-rendered SSH host private key.";
    };

    tailscaleTag = mkOption {
      type = types.str;
      default = "tag:nix-remote-builder";
      description = "Tailnet tag the builder OAuth credential may assign.";
    };

    tailscaleOAuthPath = mkOption {
      type = types.str;
      default = "/run/secrets/builder-tailscale-oauth-secret";
      description = "Runtime path of the Tailscale OAuth client secret.";
    };
  };
}
