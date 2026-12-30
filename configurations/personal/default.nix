{
  inputs,
  lib,
  pkgs,
  username,
  ...
}:
{
  imports = [
    ../common-darwin
    inputs.area-mcp.darwinModules.mcp-sops-bridge
  ];

  nix-config.repoPath = "/Users/${username}/repos/github.com/DWSR/nix-config";

  sops.secrets."linux-builder-client-key" = {
    path = "/run/secrets/linux-builder-client-key";
    mode = "0400";
    owner = "root";
  };

  programs.ssh.knownHosts.hephaestus = {
    hostNames = [ "hephaestus.tuxedo-musical.ts.net" ];
    publicKeyFile = ../../certificates/hephaestus/ssh_host_ed25519_key.pub;
  };

  nix = {
    distributedBuilds = true;
    # Prefer the remote builder over the host-local VZ linux-builder, which
    # nix-darwin appends to `nix.buildMachines` at the default priority.
    buildMachines = lib.mkBefore [
      {
        # Hold a logind inhibitor on the remote builder for the lifetime of
        # this Nix session, including connection setup and teardown.
        hostName = "hephaestus.tuxedo-musical.ts.net?remote-program=/run/current-system/sw/bin/nix-daemon-inhibited";
        systems = [
          "x86_64-linux"
          "aarch64-linux"
          "armv7l-linux"
        ];
        sshUser = "builder";
        sshKey = "/run/secrets/linux-builder-client-key";
        protocol = "ssh-ng";
        maxJobs = 2;
      }
    ];
    settings = {
      builders = "@/etc/nix/machines";
      builders-use-substitutes = true;
    };
  };

  sops = {
    defaultSopsFile = ../../secrets/Brandons-MacBook-Pro.yaml;

    # Deskflow server TLS identity (cert + private key, PEM). Decrypted to an
    # owner-only path under /run/secrets and referenced by path from the
    # personal host's home.deskflow.tls.certificateFile -- the key never enters
    # the Nix store. sops-nix's HM module is broken on darwin, so the secret is
    # declared at the system level here. Its value is in the personal host's
    # SOPS store; see home-manager/deskflow.nix.
    secrets."deskflow-cert" = {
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

  nix.linux-builder = {
    enable = true;
    package = pkgs.darwin.linux-builder-vz;
    # Keep the raw VZ disk separate from any prior QEMU builder disk.
    workingDirectory = "/var/lib/linux-builder-vz";
    systems = [
      "aarch64-linux"
      "x86_64-linux"
    ];
    # The image packager needs root for loop devices and filesystem mounts.
    # Keep that capability inside this host-local VZ guest, not on the Mac.
    config = {
      security.sudo.wheelNeedsPassword = false;
      users.users.builder.extraGroups = [ "wheel" ];
      virtualisation.cores = 4;
      virtualisation.darwin-builder = {
        diskSize = 256 * 1024;
        memorySize = 8 * 1024;
      };
    };
  };

  programs.ssh.knownHosts.linux-builder = {
    hostNames = [ "linux-builder" ];
    publicKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJBWcxb/Blaqt1auOtE+F8QUWrUotiC5qBJ+UuEWdVCb root@nixos";
  };

  # Let the invoking user SSH to the localhost-only builder; the Nix daemon
  # still accesses this key as root for ordinary distributed builds.
  system.activationScripts.postActivation.text = lib.mkAfter ''
    if [ -f /etc/nix/builder_ed25519 ]; then
      /usr/sbin/chown ${username}:staff /etc/nix/builder_ed25519
      /bin/chmod 0600 /etc/nix/builder_ed25519
    fi
  '';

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
      "etcher"
      "homerow"
      "obs"
      "vorssaint"
    ];
  };
}
