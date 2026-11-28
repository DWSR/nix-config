{
  inputs,
  lib,
  pkgs,
  username,
  ...
}:
let
  # The dedicated Linux-builder client store is operator-provisioned (see the
  # design's Operator Provisioning section and
  # flakes/builders/scripts/linux-builder-sync-from-1password.nix). Until it exists, point
  # sops-nix at an empty evaluation-only file so the host configuration still
  # evaluates; activation fails closed when sops-install-secrets cannot
  # decrypt it. No secret value is ever written here.
  linuxBuilderClientStore = ../../secrets/linux-builder-client.personal.yaml;
  linuxBuilderClientStoreForEvaluation = builtins.toFile "linux-builder-client-unprovisioned-secrets.yaml" "";
in
{
  imports = [
    ../common-darwin
    inputs.area-mcp.darwinModules.mcp-sops-bridge
  ];

  nix-config.repoPath = "/Users/${username}/repos/github.com/DWSR/nix-config";

  sops = {
    defaultSopsFile = ../../secrets/mcp.personal.yaml;

    # The nix-daemon runs as root and needs this key for remote Darwin builds.
    # Keep the decrypted SSH identity root-only and outside the Nix store.
    secrets.mac-builder-ssh-private-key = {
      sopsFile = ../../secrets/mac-builder-client.personal.yaml;
      key = "mac-builder-ssh-private-key";
      owner = "root";
      mode = "0400";
    };

    # Dedicated personal-host key for the NixOS Linux builder. It has its own
    # encrypted store and root-only runtime file so the nix-daemon can
    # authenticate to linux-builder without widening the mac-builder identity.
    # Only the runtime path enters the generated machine record; the value is
    # provisioned by the operator (see the design's Operator Provisioning
    # section and flakes/builders/scripts/linux-builder-sync-from-1password.nix).
    secrets.linux-builder-client-key = {
      sopsFile =
        if builtins.pathExists linuxBuilderClientStore then
          linuxBuilderClientStore
        else
          linuxBuilderClientStoreForEvaluation;
      key = "linux-builder-client-key";
      owner = "root";
      mode = "0400";
    };

    # Deskflow server TLS identity (cert + private key, PEM). Decrypted to an
    # owner-only path under /run/secrets and referenced by path from the
    # personal host's home.deskflow.tls.certificateFile -- the key never enters
    # the Nix store. sops-nix's HM module is broken on darwin, so the secret is
    # declared at the system level here. See secrets/deskflow-cert.personal.yaml
    # and home-manager/deskflow.nix.
    secrets."deskflow-cert" = {
      sopsFile = ../../secrets/deskflow-cert.personal.yaml;
      # The cert PEM is stored as the `data` key of a sops YAML envelope (the
      # generator uses `sops --input-type binary --output-type yaml`). Decrypt it
      # as YAML and extract that key. NOTE: do NOT use `format = "binary"` here --
      # sops-nix's binary path uses sops's binary store, which expects a JSON
      # envelope and fails on the YAML one ("cannot parse json ... invalid
      # character 'd'" from the leading `data:`).
      format = "yaml";
      key = "data";
      owner = username;
      mode = "0400";
    };
  };

  # Stock Nix 2.36.0 from the package-only nix-stock source (spec
  # flake-repository-layout, Requirement 1). The pinned platform sets do not
  # expose nixVersions.nix_2_36, so only the engine package is selected from
  # that immutable nixpkgs revision; every other package still comes from
  # pkgs.
  nix.package =
    (import inputs.nix-stock { system = pkgs.stdenv.hostPlatform.system; }).nixVersions.nix_2_36;

  nix.gc.interval = lib.mkForce {
    Hour = 3;
    Minute = 15;
  };

  home-manager.users.${username} = import ./home-manager;

  homebrew = {
    masApps = {
      "1Password for Safari" = 1569813296;
      "Apple Configurator" = 1037126344;
      "CrystalFetch" = 6454431289;
      "Discovery" = 1381004916;
      "HazeOver" = 430798174;
      "Hidden Bar" = 1452453066;
      "Kagi for Safari" = 1622835804;
      "Keynote" = 409183694;
      "Mini Motorways" = 1456188526;
      "Numbers" = 361304891;
      "Pages: Create Documents" = 361309726;
      "Refined GitHub" = 1519867270;
      "SponsorBlock" = 1573461917;
      "Tailscale" = 1475387142;
      "uBlock Origin Lite" = 6745342698;
      "Xcode" = 497799835;
    };

    casks = [
      "ungoogled-chromium"
      "oversight"
      "balenaetcher"
      "homerow"
      "obs"
      "vorssaint"
    ];
  };
}
