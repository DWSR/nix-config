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
      description = "Hostname and stable NixOS identity of the Linux builder host.";
    };

    builderUser = mkOption {
      type = types.str;
      default = "builder";
      description = "Non-root account trusted for remote builds.";
    };

    builderIsSystemUser = mkOption {
      type = types.bool;
      default = false;
      description = ''
        Provision the builder account as a system user so hosts using
        systemd-sysusers (systemd.sysusers.enable = true) can manage it.
      '';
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

    tailscaleEphemeral = mkOption {
      type = types.bool;
      default = true;
      description = ''
        Join the tailnet with `ephemeral=true`. Correct for a disposable VM
        that re-enrolls on every boot; a physical host sets this to false so
        its node and address survive service restarts and reimages.
      '';
    };
  };
}
