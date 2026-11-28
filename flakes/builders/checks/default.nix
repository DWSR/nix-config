{
  pkgs,
  system,
  home-manager,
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
}
