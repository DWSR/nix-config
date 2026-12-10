{
  pkgs,
  inputs,
  ...
}:

{
  imports = [
    inputs.sops-nix.darwinModules.default
    inputs.area-builders.darwinModules.mac-builder
    inputs.area-builders.darwinModules.mac-builder-substituters
    inputs.area-builders.darwinModules.mac-builder-tailscale
    inputs.area-audiomxd-governor.darwinModules.default
  ];

  nixpkgs.hostPlatform = "aarch64-darwin";
  nixpkgs.config.allowUnfree = true;

  macBuilder = {
    authorizedKeysSecret = "builder-" + "authorized-keys";

    substituters = [
      "https://cache.nixos.org/"
      "https://nix-community.cachix.org"
    ];
    trustedPublicKeys = [
      "cache.nixos.org-1:6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY="
      "nix-community.cachix.org-1:mB9FSh9qf2dCimDSUo8Zy7bkq5CX+/rkCWyvRCYg3Fs="
    ];
    cachePolicySystem = "aarch64-darwin";

    tailscale = {
      enable = true;
      hostname = "mac-builder";
      tag = "tag:nix-remote-builder";
      credentialPath = "/run/secrets/builder-tailscale-oauth-secret";
    };
  };

  services.tailscale.package = pkgs.tailscale;

  sops.age.keyFile = "/var/lib/sops-nix/key.txt";
  sops.age.sshKeyPaths = [ ];
  sops.gnupg.sshKeyPaths = [ ];
  sops.defaultSopsFile = ../../secrets/mac-builder.yaml;

  sops.secrets."builder-authorized-keys" = {
    mode = "0644";
    owner = "root";
    group = "wheel";
  };

  sops.secrets."builder-tailscale-oauth-secret" = {
    path = "/run/secrets/builder-tailscale-oauth-secret";
    mode = "0400";
    owner = "root";
    group = "wheel";
  };

  system.stateVersion = 7;
}
