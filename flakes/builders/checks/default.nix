{
  pkgs,
  system,
  home-manager,
  nixpkgs,
}:
let
  limaModule = ../modules/lima-vm.nix;
  linuxBuilderModule = ../modules/lima-linux-builder.nix;

  mkHome =
    {
      modules,
      username ? "fabro-test",
    }:
    home-manager.lib.homeManagerConfiguration {
      inherit pkgs;
      modules = modules ++ [
        {
          home.username = username;
          home.homeDirectory = "/Users/${username}";
          home.stateVersion = "26.05";
        }
      ];
    };

  summarizeAgent = agent: {
    inherit (agent) enable;
    config = {
      Label = agent.config.Label;
      ProgramArguments = map (argument: "${argument}") agent.config.ProgramArguments;
      RunAtLoad = agent.config.RunAtLoad;
      KeepAlive = agent.config.KeepAlive;
      ProcessType = agent.config.ProcessType;
      EnvironmentVariables = agent.config.EnvironmentVariables;
      StandardOutPath = agent.config.StandardOutPath;
      StandardErrorPath = agent.config.StandardErrorPath;
    };
  };

  summarizeHost =
    cfgName: deployBinary: config:
    let
      cfg = config.virtualisation.${cfgName};
      agentName = "lima-${cfg.name}";
      agent = config.launchd.agents.${agentName} or null;
      configYaml = cfg._configYaml or null;
      supervisor = cfg._supervisor or null;
      deploy = cfg._deploy or null;
    in
    {
      inherit (cfg)
        enable
        name
        hostname
        guestSystem
        ;
      packageName = cfg.package.name;
      hasAgent = agent != null;
      agentNames = builtins.attrNames config.launchd.agents;
      agent = if agent == null then null else summarizeAgent agent;
      packages = map (package: package.name or "") config.home.packages;
      configYamlPath = if configYaml == null then null else "${configYaml}";
      limaDirsActivationData = config.home.activation.limaVmDirs.data or "";
      supervisorTextPath =
        if supervisor == null then null else "${supervisor}/bin/lima-${cfg.name}-supervisor";
      deployTextPath = if deploy == null then null else "${deploy}/bin/${deployBinary}";
    };

  summarizeLima = summarizeHost "limaVM" "lima-vm-deploy";
  summarizeLinuxBuilder = summarizeHost "limaLinuxBuilder" "linux-builder-deploy";

  limaWith =
    extraModule:
    mkHome {
      modules = [
        limaModule
        extraModule
      ];
    };
  builderWith =
    extraModule:
    mkHome {
      username = "builder-test";
      modules = [
        linuxBuilderModule
        extraModule
      ];
    };

  rejects = config: !(builtins.tryEval config.config.home.username).success;

  darwin = pkgs.stdenv.hostPlatform.isDarwin;

  limaDisabled = summarizeLima (mkHome { modules = [ limaModule ]; }).config;

  limaEnabled =
    let
      variants = {
        defaults = { };
        portForwards = {
          portForwards = [
            {
              guestPort = 4000;
              guestIP = "127.0.0.1";
            }
          ];
        };
        mounts = {
          mounts = [
            {
              location = "~/.local/state/fabro";
              mountPoint = "/var/lib/fabro";
              writable = true;
            }
          ];
        };
        customName = {
          name = "other-vm";
        };
        hostname = {
          hostname = "fabro";
        };
        guestSystem = {
          guestSystem = "fabro-vm";
        };
        extraConfig = {
          extraLimaConfig.memory = "16GiB";
        };
        customImage = {
          image = {
            location = "/nix/store/fabro-vm-image/nixos.qcow2";
            digest = null;
          };
        };
      };
      summarize =
        extra:
        summarizeLima
          (limaWith {
            virtualisation.limaVM = {
              enable = true;
            }
            // extra;
          }).config;
    in
    if darwin then builtins.mapAttrs (_: summarize) variants else null;

  builder =
    summarizeLinuxBuilder
      (builderWith {
        virtualisation.limaLinuxBuilder.enable = true;
      }).config;

  limaRejects =
    extra:
    rejects (limaWith {
      virtualisation.limaVM = {
        enable = true;
      }
      // extra;
    });

  failures =
    if darwin then
      {
        invalidName = limaRejects { name = "Bad Name!"; };
        invalidHostname = limaRejects { hostname = "bad host"; };
        nonNativeImage = rejects (limaWith {
          virtualisation.limaVM = {
            enable = true;
            image.arch = if pkgs.stdenv.hostPlatform.isAarch64 then "x86_64" else "aarch64";
          };
        });
      }
    else
      null;

  builderGuestFailure = rejects (builderWith {
    virtualisation.limaLinuxBuilder.enable = true;
    virtualisation.limaLinuxBuilder.guestSystem = "fabro-vm";
  });

  platformGate = if darwin then null else limaRejects { };

  fixture = pkgs.writeText "lima-vm-fixture.json" (
    builtins.toJSON {
      lima = {
        disabled = limaDisabled;
        enabled = limaEnabled;
      };
      inherit
        builder
        builderGuestFailure
        failures
        platformGate
        ;
    }
  );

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
      ../modules/linux-builder.nix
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

  mkMacSubstituters =
    extraModule:
    mkNixos [
      ../modules/mac-builder-substituters.nix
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

  builderRolesFixture = pkgs.writeText "builder-roles-fixture.json" (
    builtins.toJSON {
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
      macSubstituters = {
        substituters = macSubstituters.nix.settings.substituters;
        trustedPublicKeys = macSubstituters.nix.settings.trusted-public-keys;
        hasExtraPlatforms = builtins.hasAttr "extra-platforms" macSubstituters.nix.settings;
        failedAssertions = failedAssertions macSubstituters;
      };
      macSubstitutersPrivate = {
        failedAssertions = failedAssertions macSubstitutersPrivate;
      };
      macSubstitutersWrongSystem = {
        failedAssertions = failedAssertions macSubstitutersWrongSystem;
      };
      macSubstitutersExtraPlatforms = {
        failedAssertions = failedAssertions macSubstitutersExtraPlatforms;
      };
      operators = {
        macBuilderDeploy = (pkgs.callPackage ../scripts/mac-builder-deploy.nix { }).name;
        macBuilderReadiness = (pkgs.callPackage ../scripts/mac-builder-readiness.nix { }).name;
        macBuilderSync = (pkgs.callPackage ../scripts/mac-builder-sync-from-1password.nix { }).name;
        macBuilderTailscaleAuth = (pkgs.callPackage ../scripts/mac-builder-tailscale-auth.nix { }).name;
        linuxBuilderSync = (pkgs.callPackage ../scripts/linux-builder-sync-from-1password.nix { }).name;
        linuxBuilderLiveValidate = (pkgs.callPackage ../scripts/linux-builder-live-validate.nix { }).name;
        darwinMachines =
          (pkgs.callPackage ../scripts/fabro-darwin-machines.nix {
            linuxHostName = "builder-test";
          }).name;
        darwinBuildSmoke = (pkgs.callPackage ../scripts/fabro-darwin-build-smoke.nix { }).name;
      };
    }
  );
in
{
  lima-vm-fixture =
    pkgs.runCommand "lima-vm-fixture-${system}"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
        LIMA_VM_FIXTURE = fixture;
      }
      ''
        node --test ${../tests/lima-vm}/hm-render.test.js
        touch "$out"
      '';

  builder-roles-fixture =
    pkgs.runCommand "builder-roles-fixture-${system}"
      {
        nativeBuildInputs = [ pkgs.nodejs ];
        BUILDER_ROLES_FIXTURE = builderRolesFixture;
      }
      ''
        node --test ${../tests/builder-roles}/role-render.test.js
        touch "$out"
      '';
}
