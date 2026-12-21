{
  config,
  lib,
  inputs,
  ...
}:
let
  secretStore = ../../secrets/linux-builder.yaml;
  evaluationOnlyStore = builtins.toFile "linux-builder-unprovisioned-secrets.yaml" "";
  # Interpolate the path so Nix copies the encrypted store into the closure and
  # records it as a derivation input. `toString` yields a string with no store
  # context: the boot-time preStart below would still name the path, but GC
  # would collect it as unreachable and the guest would fail to start sshd on
  # the next boot.
  selectedSopsFile =
    if builtins.pathExists secretStore then "${secretStore}" else evaluationOnlyStore;
in
{
  imports = [
    inputs.area-builders.nixosModules.linux-builder
    inputs.area-builders.nixosModules.linux-builder-lima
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
  sops.defaultSopsFile = selectedSopsFile;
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
    secret_file=${lib.escapeShellArg selectedSopsFile}
    if [ ! -s "$secret_file" ]; then
      echo "linux-builder: required encrypted SOPS store is missing or empty at $secret_file; provision it before activation (source: secrets/linux-builder.yaml)" >&2
      exit 1
    fi
    if [ ! -s ${lib.escapeShellArg config.sops.age.keyFile} ]; then
      echo "linux-builder: required SOPS age key is missing at ${config.sops.age.keyFile}; provision it before activation" >&2
      exit 1
    fi
  '';

  system.stateVersion = "26.05";
}
