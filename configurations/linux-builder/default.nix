{
  config,
  lib,
  inputs,
  ...
}:
let
  secretStore = ../../secrets/remote-builder.linux-builder.yaml;
  evaluationOnlyStore = builtins.toFile "linux-builder-unprovisioned-secrets.yaml" "";
in
{
  imports = [
    inputs.area-builders.nixosModules.linux-builder
  ];

  nixpkgs.hostPlatform = "aarch64-linux";

  linuxBuilder = {
    hostName = "linux-builder";
    builderUser = "builder";
    authorizedKeysPath = "/run/secrets/builder-authorized-keys";
    hostKeyPath = "/run/secrets/builder-ssh-host-key";
    tailscaleTag = "tag:nix-remote-builder";
    tailscaleOAuthPath = "/run/secrets/builder-tailscale-oauth-secret";
  };

  sops.useSystemdActivation = true;
  sops.age = {
    keyFile = "/var/lib/sops-nix/key.txt";
    sshKeyPaths = [ ];
  };
  sops.gnupg.sshKeyPaths = [ ];
  # The encrypted builder store is operator-provisioned by task 5.1. The
  # evaluation-only empty file keeps the portable host evaluable in advance;
  # actual activation still requires the provisioned store and age key.
  # Keep the selected path typed so the SOPS manifest derivation depends on it.
  sops.defaultSopsFile = if builtins.pathExists secretStore then secretStore else evaluationOnlyStore;
  sops.secrets = {
    "builder-authorized-keys" = {
      path = "/run/secrets/builder-authorized-keys";
      mode = "0400";
      owner = "root";
    };
    "builder-ssh-host-key" = {
      path = "/run/secrets/builder-ssh-host-key";
      mode = "0400";
      owner = "root";
    };
    "builder-tailscale-oauth-secret" = {
      path = "/run/secrets/builder-tailscale-oauth-secret";
      mode = "0400";
      owner = "root";
    };
  };

  systemd.services.sops-install-secrets.preStart = ''
    if [ ! -f ${lib.escapeShellArg (toString secretStore)} ] || [ ! -s ${lib.escapeShellArg (toString secretStore)} ]; then
      echo "linux-builder: required encrypted SOPS store is missing or empty at ${toString secretStore}; provision it before activation" >&2
      exit 1
    fi
    if [ ! -s ${lib.escapeShellArg config.sops.age.keyFile} ]; then
      echo "linux-builder: required SOPS age key is missing at ${config.sops.age.keyFile}; provision it before activation" >&2
      exit 1
    fi
  '';

  system.stateVersion = "26.05";
}
