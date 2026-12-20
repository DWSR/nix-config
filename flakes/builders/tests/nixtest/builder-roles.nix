{
  pkgs,
  nixpkgs,
  ...
}:
let
  inherit (pkgs) lib;

  mkNixos =
    extraModules:
    (nixpkgs.lib.nixosSystem {
      system = "aarch64-linux";
      modules = extraModules ++ [
        {
          nixpkgs.hostPlatform = "aarch64-linux";
          system.stateVersion = "26.05";
        }
      ];
    }).config;

  mkLinuxBuilder =
    extraModule:
    mkNixos [
      ../../modules/linux-builder.nix
      ../../modules/linux-builder-lima.nix
      {
        options.services.lima.enable = nixpkgs.lib.mkEnableOption "fixture Lima service options";
      }
      {
        linuxBuilder = {
          hostName = "builder-test";
          builderUser = "builder";
          authorizedKeysPath = "/run/secrets/test-authorized-keys";
          hostKeyPath = "/run/secrets/test-host-key";
          tailscaleTag = "tag:test-builder";
          tailscaleOAuthPath = "/run/secrets/test-oauth";
        };
      }
      extraModule
    ];

  mkPhysicalLinuxBuilder =
    extraModule:
    mkNixos [
      ../../modules/linux-builder.nix
      {
        fileSystems."/" = {
          device = "/dev/disk/by-label/nixos";
          fsType = "ext4";
        };
        linuxBuilder = {
          hostName = "builder-test";
          builderUser = "builder";
          authorizedKeysPath = "/run/secrets/test-authorized-keys";
          hostKeyPath = "/run/secrets/test-host-key";
          tailscaleTag = "tag:test-builder";
          tailscaleOAuthPath = "/run/secrets/test-oauth";
          tailscaleEphemeral = false;
        };
      }
      extraModule
    ];

  mkMacSubstituters =
    extraModule:
    mkNixos [
      ../../modules/mac-builder-substituters.nix
      {
        macBuilder = {
          substituters = [ "https://cache.example.test/" ];
          trustedPublicKeys = [ "cache.example.test-1:AAAA" ];
          cachePolicySystem = "aarch64-linux";
        };
      }
      extraModule
    ];

  failedAssertions =
    config:
    map (entry: entry.message) (
      builtins.filter (
        entry: !entry.assertion && builtins.match ".*mac-builder.*" entry.message != null
      ) config.assertions
    );

  linuxBuilder = mkLinuxBuilder { };

  physical = mkPhysicalLinuxBuilder { };

  physicalLinux = {
    hostName = physical.networking.hostName;
    # GRUB's own enable defaults to true in NixOS; the Lima module is what
    # pins the ESP layout (device=nodev, removable EFI, generation cap).
    grubDevice = physical.boot.loader.grub.device;
    grubEfiInstallAsRemovable = physical.boot.loader.grub.efiInstallAsRemovable;
    interfaceNames = builtins.attrNames physical.networking.firewall.interfaces;
    tailscaleAllowedTCPPorts =
      physical.networking.firewall.interfaces.${physical.services.tailscale.interfaceName}.allowedTCPPorts;
    tailscaleAuthScript = physical.systemd.services.builder-tailscale-auth.script;
  };

  macSubstituters = mkMacSubstituters { };

  macSubstitutersPrivate = mkMacSubstituters {
    macBuilder = {
      substituters = nixpkgs.lib.mkForce [ "https://attic.private.example/" ];
      trustedPublicKeys = nixpkgs.lib.mkForce [ "attic.private.example-1:AAAA" ];
    };
  };

  macSubstitutersWrongSystem = mkMacSubstituters {
    macBuilder.cachePolicySystem = nixpkgs.lib.mkForce "x86_64-darwin";
  };

  macSubstitutersExtraPlatforms = mkMacSubstituters {
    nix.settings."extra-platforms" = [ "x86_64-darwin" ];
  };

  linux = {
    hostPlatform = linuxBuilder.nixpkgs.hostPlatform.system;
    inherit (linuxBuilder.networking) hostName;
    nix = {
      enabled = linuxBuilder.nix.enable;
      experimentalFeatures = linuxBuilder.nix.settings.experimental-features;
      extraPlatforms = linuxBuilder.nix.settings.extra-platforms;
      maxJobs = linuxBuilder.nix.settings.max-jobs;
      buildUsersGroup = linuxBuilder.nix.settings.build-users-group;
      trustedUsers = linuxBuilder.nix.settings.trusted-users;
    };
    wheelNeedsPassword = linuxBuilder.security.sudo.wheelNeedsPassword;
    builderUser = {
      isNormalUser = linuxBuilder.users.users.builder.isNormalUser;
      group = linuxBuilder.users.users.builder.group;
    };
    ssh = {
      inherit (linuxBuilder.services.openssh) enable openFirewall;
      hostKeys = map (key: { inherit (key) path type; }) linuxBuilder.services.openssh.hostKeys;
      allowGroups = linuxBuilder.services.openssh.settings.AllowGroups;
      passwordAuthentication = linuxBuilder.services.openssh.settings.PasswordAuthentication;
      permitRootLogin = linuxBuilder.services.openssh.settings.PermitRootLogin;
    };
    firewall = {
      limaAllowedTCPPorts = linuxBuilder.networking.firewall.interfaces.eth0.allowedTCPPorts;
      tailscaleAllowedTCPPorts =
        linuxBuilder.networking.firewall.interfaces.${linuxBuilder.services.tailscale.interfaceName}.allowedTCPPorts;
    };
    authorizedKeysScript = linuxBuilder.systemd.services.builder-authorized-keys.script;
    tailscaleAuthScript = linuxBuilder.systemd.services.builder-tailscale-auth.script;
    tailscale = {
      inherit (linuxBuilder.services.tailscale) enable openFirewall;
    };
    gc = {
      inherit (linuxBuilder.nix.gc) automatic dates options;
    };
    optimise = {
      inherit (linuxBuilder.nix.optimise) automatic dates;
    };
  };

  mac = {
    substituters = macSubstituters.nix.settings.substituters;
    trustedPublicKeys = macSubstituters.nix.settings.trusted-public-keys;
    hasExtraPlatforms = builtins.hasAttr "extra-platforms" macSubstituters.nix.settings;
    failedAssertions = failedAssertions macSubstituters;
  };

  operators = {
    macBuilderDeploy = (pkgs.callPackage ../../scripts/mac-builder-deploy.nix { }).name;
    macBuilderReadiness = (pkgs.callPackage ../../scripts/mac-builder-readiness.nix { }).name;
    macBuilderSync = (pkgs.callPackage ../../scripts/mac-builder-sync-from-1password.nix { }).name;
    macBuilderTailscaleAuth = (pkgs.callPackage ../../scripts/mac-builder-tailscale-auth.nix { }).name;
    linuxBuilderSync = (pkgs.callPackage ../../scripts/linux-builder-sync-from-1password.nix { }).name;
    hephaestusSync = (pkgs.callPackage ../../scripts/hephaestus-sync-from-1password.nix { }).name;
    linuxBuilderLiveValidate =
      (pkgs.callPackage ../../scripts/linux-builder-live-validate/package.nix { }).name;
    darwinMachines =
      (pkgs.callPackage ../../scripts/fabro-darwin-machines.nix {
        linuxHostName = "builder-test";
      }).name;
    darwinBuildSmoke = (pkgs.callPackage ../../scripts/fabro-darwin-build-smoke.nix { }).name;
  };
in
{
  suites."builders/builder-roles".tests = [
    {
      name = "linux builder role renders native platform and trust settings";
      type = "unit";
      expected = {
        hostPlatform = "aarch64-linux";
        hostName = "builder-test";
        nix = {
          enabled = true;
          experimentalFeatures = [
            "nix-command"
            "flakes"
          ];
          extraPlatforms = [ ];
          maxJobs = 4;
          buildUsersGroup = "nixbld";
          trustedUsers = [ "builder" ];
        };
        wheelNeedsPassword = false;
        builderUser = {
          isNormalUser = true;
          group = "builder";
        };
      };
      actual = {
        inherit (linux)
          hostPlatform
          hostName
          nix
          wheelNeedsPassword
          builderUser
          ;
      };
    }
    {
      name = "linux builder role renders SSH, secret runtime paths, and tailnet identity";
      type = "assertions";
      assertions = {
        "openssh is enabled without opening the global firewall" =
          linux.ssh.enable && !linux.ssh.openFirewall;
        "openssh admits the builder and wheel groups with key-only root-denied access" =
          linux.ssh.allowGroups == [
            "builder"
            "wheel"
          ]
          && !linux.ssh.passwordAuthentication
          && linux.ssh.permitRootLogin == "no";
        "openssh uses the configured ed25519 host key" =
          linux.ssh.hostKeys == [
            {
              path = "/run/secrets/test-host-key";
              type = "ed25519";
            }
          ];
        "the Lima and Tailscale interfaces allow SSH" =
          linux.firewall.limaAllowedTCPPorts == [ 22 ] && linux.firewall.tailscaleAllowedTCPPorts == [ 22 ];
        "authorized keys script resolves the SOPS secret into the builder account" =
          lib.hasInfix "/run/secrets/test-authorized-keys" linux.authorizedKeysScript
          && lib.hasInfix "/home/builder/.ssh" linux.authorizedKeysScript
          && lib.hasInfix "-o builder -g builder" linux.authorizedKeysScript;
        "tailscale auth script resolves the SOPS credential and host identity" =
          lib.hasInfix "/run/secrets/test-oauth" linux.tailscaleAuthScript
          && lib.hasInfix "--hostname=builder-test" linux.tailscaleAuthScript
          && lib.hasInfix "--advertise-tags=tag:test-builder" linux.tailscaleAuthScript;
        "tailscale is enabled and opens the firewall" =
          linux.tailscale.enable && linux.tailscale.openFirewall;
        "daily garbage collection and optimise match the builder role" =
          linux.gc == {
            automatic = true;
            dates = [ "daily" ];
            options = "--delete-older-than 7d";
          }
          &&
            linux.optimise == {
              automatic = true;
              dates = [ "daily" ];
            };
      };
    }
    {
      name = "mac builder cache policy uses the supplied public trusts only";
      type = "assertions";
      assertions = {
        "only the supplied public substituter is configured" =
          mac.substituters == [ "https://cache.example.test/" ];
        "only the supplied public trusted key is configured" =
          mac.trustedPublicKeys == [ "cache.example.test-1:AAAA" ];
        "no extra-platforms setting is configured" = !mac.hasExtraPlatforms;
        "the public cache policy has no mac-builder assertion failures" = mac.failedAssertions == [ ];
      };
    }
    {
      name = "mac builder cache policy rejects private caches, wrong systems, and extra platforms";
      type = "assertions";
      assertions = {
        "the public policy is the valid control" = mac.failedAssertions == [ ];
        "a private cache host is rejected" =
          lib.elem "mac-builder cache policy must not include a private cache host" (
            failedAssertions macSubstitutersPrivate
          );
        "a wrong cache policy system is rejected" =
          lib.elem "mac-builder cache policy requires the configured builder system" (
            failedAssertions macSubstitutersWrongSystem
          );
        "extra platforms are rejected" =
          lib.elem "mac-builder must not configure nix.settings.extra-platforms" (
            failedAssertions macSubstitutersExtraPlatforms
          );
      };
    }
    {
      name = "physical linux builder role leaves the Lima defaults off and stays persistent";
      type = "assertions";
      assertions = {
        "the physical fixture renders the neutral host name" = physicalLinux.hostName == "builder-test";
        "the Lima GRUB ESP layout is not configured" =
          physicalLinux.grubDevice == "" && !physicalLinux.grubEfiInstallAsRemovable;
        "only the Tailscale interface allows SSH" =
          physicalLinux.interfaceNames == [ physical.services.tailscale.interfaceName ]
          && physicalLinux.tailscaleAllowedTCPPorts == [ 22 ];
        "a physical host joins the tailnet persistently" =
          lib.hasInfix "preauthorized=true" physicalLinux.tailscaleAuthScript
          && !lib.hasInfix "ephemeral=true" physicalLinux.tailscaleAuthScript;
      };
    }
    {
      name = "portable builder operator tools resolve from the area";
      type = "unit";
      expected = {
        macBuilderDeploy = "mac-builder-deploy";
        macBuilderReadiness = "mac-builder-readiness";
        macBuilderSync = "mac-builder-sync-from-1password";
        macBuilderTailscaleAuth = "mac-builder-tailscale-auth";
        linuxBuilderSync = "linux-builder-sync-from-1password";
        hephaestusSync = "hephaestus-sync-from-1password";
        linuxBuilderLiveValidate = "linux-builder-live-validate";
        darwinMachines = "fabro-darwin-machines";
        darwinBuildSmoke = "fabro-darwin-build-smoke";
      };
      actual = operators;
    }
  ];
}
