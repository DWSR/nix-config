{
  pkgs,
  homeManager,
  ...
}:
let
  inherit (pkgs) lib;

  isDarwin = pkgs.stdenv.hostPlatform.isDarwin;

  limaModule = ../../modules/lima-vm.nix;
  linuxBuilderModule = ../../modules/lima-linux-builder.nix;

  mkHome =
    {
      modules,
      username ? "fabro-test",
    }:
    homeManager.lib.homeManagerConfiguration {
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
      configYaml = if configYaml == null then null else builtins.readFile configYaml;
      limaDirsActivationData = config.home.activation.limaVmDirs.data or "";
      supervisorText =
        if supervisor == null then
          null
        else
          builtins.readFile "${supervisor}/bin/lima-${cfg.name}-supervisor";
      deployText = if deploy == null then null else builtins.readFile "${deploy}/bin/${deployBinary}";
    };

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

  rejectsLima =
    extra:
    !(builtins.tryEval
      (limaWith {
        virtualisation.limaVM = {
          enable = true;
        }
        // extra;
      }).config.virtualisation.limaVM._configYaml
    ).success;

  rejectsBuilderGuest =
    !(builtins.tryEval
      (builderWith {
        virtualisation.limaLinuxBuilder.enable = true;
        virtualisation.limaLinuxBuilder.guestSystem = "fabro-vm";
      }).config.virtualisation.limaLinuxBuilder._configYaml
    ).success;

  lines = text: lib.splitString "\n" text;

  anyLine = text: pattern: lib.any (line: builtins.match pattern line != null) (lines text);

  lineIndex =
    text: pattern:
    let
      entries = lines text;
      matches = builtins.filter (index: builtins.match pattern (builtins.elemAt entries index) != null) (
        lib.range 0 (builtins.length entries - 1)
      );
    in
    if matches == [ ] then null else builtins.head matches;

  blockLines =
    text: key:
    let
      entries = lines text;
      start = lineIndex text "${key}:";
      takeIndented =
        index:
        if index >= builtins.length entries then
          [ ]
        else
          let
            line = builtins.elemAt entries index;
          in
          if builtins.match " +.*" line != null || builtins.match " *" line != null then
            [ line ] ++ takeIndented (index + 1)
          else
            [ ];
    in
    if start == null then [ ] else takeIndented (start + 1);

  blockHas =
    text: key: pattern:
    lib.any (line: builtins.match pattern line != null) (blockLines text key);

  limaDisabled =
    summarizeHost "limaVM" "lima-vm-deploy"
      (mkHome { modules = [ limaModule ]; }).config;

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

  summarizeVariant =
    extra:
    summarizeHost "limaVM" "lima-vm-deploy"
      (limaWith {
        virtualisation.limaVM = {
          enable = true;
        }
        // extra;
      }).config;

  limaEnabled = if isDarwin then builtins.mapAttrs (_: summarizeVariant) variants else null;

  builder =
    summarizeHost "limaLinuxBuilder" "linux-builder-deploy"
      (builderWith {
        virtualisation.limaLinuxBuilder.enable = true;
      }).config;

  failures =
    if isDarwin then
      {
        invalidName = rejectsLima { name = "Bad Name!"; };
        invalidHostname = rejectsLima { hostname = "bad host"; };
        nonNativeImage = rejectsLima {
          image.arch = if pkgs.stdenv.hostPlatform.isAarch64 then "x86_64" else "aarch64";
        };
      }
    else
      null;

  platformGate = if isDarwin then null else rejectsLima { };

  imageArch = if pkgs.stdenv.hostPlatform.isAarch64 then "aarch64" else "x86_64";

  imageLocation = "https://github.com/nixos-lima/nixos-lima/releases/download/v0.2.2/nixos-lima-v0.2.2-${imageArch}.qcow2";

  pinnedImageDigests = {
    aarch64 = "sha512:bfcb703cdbad28cfd27438dc009408a859f3c4f575d3598d9627ea712c66128e0fa015de2010ce42bb724abc49f45029a4fc81891fb1a04c567378a6fdf31903";
    x86_64 = "sha512:cdf15475c6f799d3a355da50147fa81316e43e159b1b2e76eb21046f9fe8499770840ef876daaf85a2f5eb3a73445c4fa87d0337533fdf6f116d80c40806fbc9";
  };

  imageDigest = pinnedImageDigests.${imageArch};

  builderImageDigest = pinnedImageDigests.aarch64;

  defaultYaml = limaEnabled.defaults.configYaml;

  commonTests = [
    {
      name = "builder adapter renders an independent NixOS Lima instance";
      type = "assertions";
      assertions = {
        "the dedicated builder identity is enabled" =
          builder.enable
          && builder.name == "linux-builder"
          && builder.hostname == "linux-builder"
          && builder.guestSystem == "linux-builder";
        "the builder package provides lima" = builtins.match "lima-[0-9].*" builder.packageName != null;
        "the builder pins the nixos-lima v0.2.2 aarch64 image" =
          anyLine builder.configYaml " *location: https://github\\.com/nixos-lima/nixos-lima/releases/download/v0\\.2\\.2/nixos-lima-v0\\.2\\.2-aarch64\\.qcow2";
        "the builder pins the exact sha512 image digest" =
          anyLine builder.configYaml " *digest: ?['\"]?${builderImageDigest}['\"]?"
          && anyLine builder.configYaml " *digest: sha512:[0-9a-f]+";
        "the builder uses the VZ driver on the native architecture" =
          anyLine builder.configYaml " *vmType: vz" && anyLine builder.configYaml " *- arch: aarch64";
        "the builder allocates its dedicated compute" =
          anyLine builder.configYaml " *cpus: 4"
          && anyLine builder.configYaml " *memory: 8GiB"
          && anyLine builder.configYaml " *disk: 128GiB";
        "the builder disables dynamic forwarding with the catch-all rule" =
          anyLine builder.configYaml " *- guestIP: 0\\.0\\.0\\.0"
          && anyLine builder.configYaml " *guestIPMustBeZero: false"
          && anyLine builder.configYaml " *proto: any"
          && anyLine builder.configYaml " *ignore: true";
        "the builder does not forward guest port 68" = !(anyLine builder.configYaml " *guestPort: 68");
      };
    }
    {
      name = "builder adapter exposes its dedicated lifecycle and deployment wiring";
      type = "assertions";
      assertions = {
        "the builder registers its launchd agent" =
          builder.hasAgent
          && builder.agent.enable
          && builder.agent.config.Label == "dev.dwsr.lima-linux-builder";
        "the agent runs the dedicated supervisor" =
          builtins.match ".*/lima-linux-builder-supervisor" (
            builtins.head builder.agent.config.ProgramArguments
          ) != null;
        "the agent preserves background restart semantics" =
          builder.agent.config.RunAtLoad
          && !builder.agent.config.KeepAlive.SuccessfulExit
          && builder.agent.config.ProcessType == "Background";
        "the supervisor creates the instance from the rendered config before starting" =
          lib.hasInfix "limactl --tty=false create --name=\"$name\" \"$config\"" builder.supervisorText
          && lib.hasInfix "exec limactl --tty=false start --foreground \"$name\"" builder.supervisorText;
        "home packages carry the deploy tool" = lib.any (
          name: lib.hasPrefix "linux-builder-deploy" name
        ) builder.packages;
        "the deploy script streams the locked tree over ssh without cloning" =
          lib.hasInfix "usage: linux-builder-deploy [REPO]" builder.deployText
          && lib.hasInfix "[ ! -f \"$repo/flake.nix\" ] || [ ! -f \"$repo/flake.lock\" ]" builder.deployText
          && lib.hasInfix "ssh -F \"$sshConfig\" \"$remoteHost\" \"$@\"" builder.deployText
          && lib.hasInfix "sshConfig=\"$LIMA_HOME/$name/ssh.config\"" builder.deployText
          && !(lib.hasInfix "remote -- " builder.deployText)
          && lib.hasInfix "tar --exclude=.git" builder.deployText
          && lib.hasInfix "-cf - -C \"$repo\" ." builder.deployText
          && lib.hasInfix "system=linux-builder\n" builder.deployText
          && lib.hasInfix "nixos-rebuild switch --sudo --no-update-lock-file --flake '$scratch#$system'" builder.deployText;
      };
    }
    {
      name = "builder guest identity cannot drift from its dedicated instance";
      type = "assertions";
      assertions = {
        "a foreign guestSystem is rejected" = rejectsBuilderGuest;
        "the valid linux-builder control renders the dedicated instance" =
          builder.enable && builder.guestSystem == "linux-builder" && builder.hasAgent;
      };
    }
    {
      name = "disabled configuration registers no launchd agent";
      type = "unit";
      expected = {
        hasAgent = false;
        agent = null;
        configYaml = null;
        supervisorText = null;
      };
      actual = {
        inherit (limaDisabled)
          hasAgent
          agent
          configYaml
          supervisorText
          ;
      };
    }
  ];

  darwinTests = [
    {
      name = "enabled configuration registers the launchd agent on lima defaults";
      type = "assertions";
      assertions = {
        "the default instance registers the fabro launchd agent" =
          limaEnabled.defaults.hasAgent
          && limaEnabled.defaults.packageName == "lima-2.3.0"
          && limaEnabled.defaults.agent.enable;
        "the launchd label and supervisor argument match the instance" =
          limaEnabled.defaults.agent.config.Label == "dev.dwsr.lima-fabro"
          &&
            builtins.match ".*/lima-fabro-supervisor" (
              builtins.head limaEnabled.defaults.agent.config.ProgramArguments
            ) != null;
        "the launchd keepalive and process type preserve the lifecycle" =
          limaEnabled.defaults.agent.config.RunAtLoad
          && !limaEnabled.defaults.agent.config.KeepAlive.SuccessfulExit
          && limaEnabled.defaults.agent.config.ProcessType == "Background";
        "the agent environment points at the private lima home and user home" =
          limaEnabled.defaults.agent.config.EnvironmentVariables.LIMA_HOME
          == "/Users/fabro-test/.local/state/lima"
          && limaEnabled.defaults.agent.config.EnvironmentVariables.HOME == "/Users/fabro-test";
        "the agent PATH carries lima and openssh before the fixed system tail" =
          let
            pathComponents = lib.splitString ":" limaEnabled.defaults.agent.config.EnvironmentVariables.PATH;
          in
          lib.any (entry: builtins.match ".*lima-[0-9].*/bin" entry != null) pathComponents
          && lib.any (entry: builtins.match ".*openssh-[^/]*/bin" entry != null) pathComponents
          &&
            lib.sublist (builtins.length pathComponents - 5) 5 pathComponents == [
              "/usr/local/bin"
              "/usr/bin"
              "/bin"
              "/usr/sbin"
              "/sbin"
            ];
        "the agent logs into the lima-vm log directory" =
          limaEnabled.defaults.agent.config.StandardOutPath
          == "/Users/fabro-test/Library/Logs/lima-vm/lima-fabro.log"
          &&
            limaEnabled.defaults.agent.config.StandardErrorPath
            == "/Users/fabro-test/Library/Logs/lima-vm/lima-fabro.error.log";
        "home packages carry lima and lima-vmctl" =
          lib.any (name: lib.hasPrefix "lima-" name) limaEnabled.defaults.packages
          && lib.any (name: lib.hasPrefix "lima-vmctl" name) limaEnabled.defaults.packages;
      };
    }
    {
      name = "rendered Lima YAML matches the module defaults";
      type = "assertions";
      assertions = {
        "the default YAML pins the nixos-lima release image for the host architecture" =
          anyLine defaultYaml " *images:"
          && lib.hasInfix "location: ${imageLocation}" defaultYaml
          && lib.hasInfix "arch: ${imageArch}" defaultYaml;
        "the default YAML pins the exact sha512 image digest" =
          anyLine defaultYaml " *digest: ?['\"]?${imageDigest}['\"]?"
          && anyLine defaultYaml " *digest: sha512:[0-9a-f]+";
        "the default YAML uses the VZ driver and default compute" =
          anyLine defaultYaml " *vmType: vz"
          && anyLine defaultYaml " *cpus: 8"
          && anyLine defaultYaml " *memory: 12GiB"
          && anyLine defaultYaml " *disk: 128GiB";
        "the default YAML mounts nothing and disables containerd" =
          lib.hasInfix "mounts: []" defaultYaml
          && blockHas defaultYaml "containerd" " +system: ?['\"]?false['\"]?"
          && blockHas defaultYaml "containerd" " +user: ?['\"]?false['\"]?";
        "dynamic port forwarding is disabled by the catch-all ignore rule" =
          anyLine defaultYaml " *- guestIP: 0\\.0\\.0\\.0"
          && anyLine defaultYaml " *guestIPMustBeZero: false"
          && anyLine defaultYaml " *proto: any"
          && anyLine defaultYaml " *ignore: true";
        "the default YAML does not forward guest port 68" = !(anyLine defaultYaml " *guestPort: 68");
      };
    }
    {
      name = "explicit portForwards render before the catch-all ignore rule";
      type = "assertions";
      assertions = {
        "the explicit forward precedes the catch-all rule" =
          let
            yaml = limaEnabled.portForwards.configYaml;
            explicit = lineIndex yaml " *guestPort: 4000";
            catchAll = lineIndex yaml " *guestIPMustBeZero: false";
          in
          explicit != null && catchAll != null && explicit < catchAll;
      };
    }
    {
      name = "mounts entries render into the Lima YAML";
      type = "assertions";
      assertions = {
        "the declared mount renders its location, mount point, and writability" =
          anyLine limaEnabled.mounts.configYaml " *- location: ~/\\.local/state/fabro"
          && anyLine limaEnabled.mounts.configYaml " *mountPoint: /var/lib/fabro"
          && anyLine limaEnabled.mounts.configYaml " *writable: true";
        "the activation pre-creates the host share source" =
          lib.hasInfix "/Users/fabro-test/.local/state/fabro" limaEnabled.mounts.limaDirsActivationData;
      };
    }
    {
      name = "supervisor creates the instance on first run and supervises in the foreground";
      type = "assertions";
      assertions = {
        "the supervisor exports the private LIMA_HOME" =
          lib.hasInfix "export LIMA_HOME=/Users/fabro-test/.local/state/lima" limaEnabled.defaults.supervisorText;
        "the supervisor creates a missing instance from the module config" =
          lib.hasInfix "if ! limactl list --json \"$name\" >/dev/null 2>&1; then" limaEnabled.defaults.supervisorText
          && lib.hasInfix "limactl --tty=false create --name=\"$name\" \"$config\"" limaEnabled.defaults.supervisorText;
        "the supervisor runs limactl in the foreground" =
          lib.hasInfix "exec limactl --tty=false start --foreground \"$name\"" limaEnabled.defaults.supervisorText;
      };
    }
    {
      name = "custom instance name propagates to the agent and plist label";
      type = "assertions";
      assertions = {
        "the custom name keys the single agent and plist label" =
          limaEnabled.customName.agentNames == [ "lima-other-vm" ]
          && limaEnabled.customName.agent.config.Label == "dev.dwsr.lima-other-vm";
        "the supervisor argument and log path use the custom name" =
          builtins.match ".*/lima-other-vm-supervisor" (
            builtins.head limaEnabled.customName.agent.config.ProgramArguments
          ) != null
          &&
            limaEnabled.customName.agent.config.StandardOutPath
            == "/Users/fabro-test/Library/Logs/lima-vm/lima-other-vm.log";
      };
    }
    {
      name = "invalid instance names fail the eval loudly";
      type = "assertions";
      assertions = {
        "an invalid lima instance name is rejected" = failures.invalidName;
        "the valid default name remains the control" =
          limaEnabled.defaults.hasAgent && limaEnabled.defaults.name == "fabro";
      };
    }
    {
      name = "default configuration renders only the podman-group provision";
      type = "assertions";
      assertions = {
        "the default provision runs in system mode" =
          anyLine defaultYaml " *provision:" && anyLine defaultYaml " *- mode: system";
        "the provision grants the cidata user the podman group without Lima internals" =
          lib.hasInfix "grep -q '^podman:' /etc/group" defaultYaml
          && lib.hasInfix "usermod -aG podman" defaultYaml
          && lib.hasInfix "stat -c %U /run/host-services" defaultYaml
          && !(lib.hasInfix "LIMA_CIDATA" defaultYaml);
        "the default configuration does not set a guest hostname" =
          !(lib.hasInfix "/proc/sys/kernel/hostname" defaultYaml);
      };
    }
    {
      name = "setting hostname adds a booted-every-boot provisioning script";
      type = "assertions";
      assertions = {
        "the hostname variant renders the system provision" =
          anyLine limaEnabled.hostname.configYaml " *provision:"
          && anyLine limaEnabled.hostname.configYaml " *- mode: system";
        "the hostname provision writes the configured guest hostname" =
          lib.hasInfix "echo fabro >/proc/sys/kernel/hostname" limaEnabled.hostname.configYaml;
      };
    }
    {
      name = "guestSystem unset ships no deploy script";
      type = "unit";
      expected = {
        deployText = null;
        hasDeployPackage = false;
      };
      actual = {
        inherit (limaEnabled.defaults) deployText;
        hasDeployPackage = lib.any (
          name: lib.hasPrefix "lima-vm-deploy" name
        ) limaEnabled.defaults.packages;
      };
    }
    {
      name = "guestSystem ships a deploy script with tar-over-ssh and no repo clone";
      type = "assertions";
      assertions = {
        "the deploy script uses the instance ssh config and streams a tarball" =
          lib.hasInfix "usage: lima-vm-deploy [REPO]" limaEnabled.guestSystem.deployText
          && lib.hasInfix "ssh -F \"$sshConfig\" \"$remoteHost\"" limaEnabled.guestSystem.deployText
          && lib.hasInfix "sshConfig=\"$LIMA_HOME/$name/ssh.config\"" limaEnabled.guestSystem.deployText
          && lib.hasInfix "tar --exclude=.git" limaEnabled.guestSystem.deployText
          && lib.hasInfix "-cf - -C \"$repo\" ." limaEnabled.guestSystem.deployText;
        "the deploy script switches the declared guest system" =
          lib.hasInfix "system=fabro-vm\n" limaEnabled.guestSystem.deployText
          && lib.hasInfix "nixos-rebuild switch --sudo --flake '$scratch#$system'" limaEnabled.guestSystem.deployText
          && lib.hasInfix "switched guest to '$system'" limaEnabled.guestSystem.deployText;
      };
    }
    {
      name = "invalid hostnames fail the eval loudly";
      type = "assertions";
      assertions = {
        "an invalid guest hostname is rejected" = failures.invalidHostname;
        "the default hostname-free configuration remains the control" =
          limaEnabled.defaults.hasAgent && limaEnabled.defaults.hostname == null;
      };
    }
    {
      name = "extraLimaConfig merges over the rendered keys";
      type = "assertions";
      assertions = {
        "the override replaces the rendered memory key" =
          anyLine limaEnabled.extraConfig.configYaml " *memory: 16GiB"
          && !(anyLine limaEnabled.extraConfig.configYaml " *memory: 12GiB");
      };
    }
    {
      name = "a custom image can point at a store path without a digest";
      type = "assertions";
      assertions = {
        "the custom image location renders without a digest" =
          lib.hasInfix "location: /nix/store/fabro-vm-image/nixos.qcow2" limaEnabled.customImage.configYaml
          && !(anyLine limaEnabled.customImage.configYaml " *digest:.*");
      };
    }
    {
      name = "non-native image arch under the VZ driver fails the eval";
      type = "assertions";
      assertions = {
        "a foreign-architecture image is rejected" = failures.nonNativeImage;
        "the native default image remains the control" =
          anyLine defaultYaml " *- arch: ${imageArch}" && anyLine defaultYaml " *vmType: vz";
      };
    }
  ];

  linuxTests = [
    {
      name = "enabling virtualisation.limaVM on a non-Darwin host fails the platform gate";
      type = "assertions";
      assertions = {
        "the module platform gate rejects enabling limaVM on a non-Darwin host" = platformGate;
        "the disabled configuration remains the valid control" =
          !limaDisabled.enable && !limaDisabled.hasAgent;
      };
    }
  ];
in
{
  suites."builders/lima-vm".tests =
    commonTests ++ lib.optionals isDarwin darwinTests ++ lib.optionals (!isDarwin) linuxTests;
}
