# Root-owned Lima Nixtest cases (spec nixtest-root-contracts, task 2.2;
# Requirements 1.1-1.4, 2.1-2.4, 3.1-3.3, 4.1-4.4, 5.1-5.4).
#
# The subjects are the actual personal Home Manager Lima projections and the
# standalone Mac-guest fixture the baseline renders from the locked
# home-manager/nixpkgs inputs and the real lima-mac-guest module. The standalone
# disabled/enabled configurations stay distinct from the actual personal host
# cases. No Lima instance is started or stopped and no service command runs.
{
  lib,
  personal,
  disabledGuest,
  enabledGuest,
  ...
}:
let
  inherit (lib) hasInfix;

  search = pattern: text: builtins.length (builtins.split pattern text) > 1;

  macGuestUser = "macguest-test";
  macGuestHome = "/Users/${macGuestUser}";
  macGuestLimaHome = "${macGuestHome}/.local/state/lima";

  macGuest = enabledGuest.virtualisation.limaMacGuest;
  macGuestSupervisorAgent = enabledGuest.launchd.agents."lima-mac-builder";
  macGuestForwardAgent = enabledGuest.launchd.agents."lima-mac-builder-forward";
  macGuestYaml = builtins.readFile macGuest._configYaml;
  macGuestSupervisorText = builtins.readFile (
    macGuest._supervisor + "/bin/lima-mac-builder-supervisor"
  );
  macGuestForwardText = builtins.readFile (macGuest._forward + "/bin/lima-mac-builder-forward");

  disabledObserved = {
    hasSupervisorAgent = disabledGuest.launchd.agents ? lima-mac-builder;
    supervisorAgent = disabledGuest.launchd.agents.lima-mac-builder or null;
    hasForwardAgent = disabledGuest.launchd.agents ? lima-mac-builder-forward;
    forwardAgent = disabledGuest.launchd.agents.lima-mac-builder-forward or null;
    configYaml =
      if (disabledGuest.virtualisation.limaMacGuest._configYaml or null) != null then
        builtins.readFile disabledGuest.virtualisation.limaMacGuest._configYaml
      else
        null;
    supervisorText =
      if (disabledGuest.virtualisation.limaMacGuest._supervisor or null) != null then
        builtins.readFile (
          disabledGuest.virtualisation.limaMacGuest._supervisor + "/bin/lima-mac-builder-supervisor"
        )
      else
        null;
    forwardText =
      if (disabledGuest.virtualisation.limaMacGuest._forward or null) != null then
        builtins.readFile (
          disabledGuest.virtualisation.limaMacGuest._forward + "/bin/lima-mac-builder-forward"
        )
      else
        null;
  };

  personalUser = "brandonmcnama";
  personalHome = "/Users/${personalUser}";
  personalMacGuest = personal.virtualisation.limaMacGuest;
  personalLima = personal.virtualisation.limaVM;
  personalBuilder = personal.virtualisation.limaLinuxBuilder;
  personalMacGuestYaml = builtins.readFile personalMacGuest._configYaml;
  personalLimaYaml = builtins.readFile personalLima._configYaml;

  packageDrv = package: builtins.unsafeDiscardStringContext package.drvPath;
in
{
  suites."root/lima".tests = [
    {
      name = "disabled configuration registers no launchd agents";
      type = "unit";
      expected = {
        hasSupervisorAgent = false;
        supervisorAgent = null;
        hasForwardAgent = false;
        forwardAgent = null;
        configYaml = null;
        supervisorText = null;
        forwardText = null;
      };
      actual = disabledObserved;
    }
    {
      name = "enabled configuration registers both launchd agents";
      type = "assertions";
      assertions = {
        "the supervisor agent is registered and enabled" =
          enabledGuest.launchd.agents ? lima-mac-builder && macGuestSupervisorAgent.enable;
        "the supervisor agent keeps the baseline label and program" =
          macGuestSupervisorAgent.config.Label == "dev.dwsr.lima-mac-builder"
          && search "lima-mac-builder-supervisor$" (
            builtins.head macGuestSupervisorAgent.config.ProgramArguments
          )
          && macGuestSupervisorAgent.config.RunAtLoad
          && macGuestSupervisorAgent.config.KeepAlive.SuccessfulExit == false
          && macGuestSupervisorAgent.config.ProcessType == "Background";
        "the supervisor agent uses the standalone guest environment and log paths" =
          macGuestSupervisorAgent.config.EnvironmentVariables.LIMA_HOME == macGuestLimaHome
          && macGuestSupervisorAgent.config.EnvironmentVariables.HOME == macGuestHome
          &&
            macGuestSupervisorAgent.config.StandardOutPath
            == "${macGuestHome}/Library/Logs/lima-vm/lima-mac-builder.log"
          &&
            macGuestSupervisorAgent.config.StandardErrorPath
            == "${macGuestHome}/Library/Logs/lima-vm/lima-mac-builder.error.log";
        "the forward agent is registered and enabled" =
          enabledGuest.launchd.agents ? lima-mac-builder-forward && macGuestForwardAgent.enable;
        "the forward agent keeps the baseline label and program" =
          macGuestForwardAgent.config.Label == "dev.dwsr.lima-mac-builder-forward"
          && search "lima-mac-builder-forward$" (builtins.head macGuestForwardAgent.config.ProgramArguments)
          && macGuestForwardAgent.config.RunAtLoad
          && macGuestForwardAgent.config.KeepAlive == true
          && macGuestForwardAgent.config.ProcessType == "Background";
        "the forward agent uses the standalone guest environment and log paths" =
          macGuestForwardAgent.config.EnvironmentVariables.LIMA_HOME == macGuestLimaHome
          && macGuestForwardAgent.config.EnvironmentVariables.HOME == macGuestHome
          &&
            macGuestForwardAgent.config.StandardOutPath
            == "${macGuestHome}/Library/Logs/lima-vm/lima-mac-builder-forward.log"
          &&
            macGuestForwardAgent.config.StandardErrorPath
            == "${macGuestHome}/Library/Logs/lima-vm/lima-mac-builder-forward.error.log";
      };
    }
    {
      name = "rendered guest YAML matches the module contract";
      type = "assertions";
      assertions = {
        "the guest is a Darwin VZ VM" =
          search "os: ?Darwin" macGuestYaml && search "vmType: ?['\"]?vz['\"]?" macGuestYaml;
        "the guest pins the Apple restore image and digest" =
          search "location: ?['\"]?https://updates\\.cdn-apple\\.com/2026FallFCS/59241290-5d51-4ca8-9df4-31624b9a4eac/UniversalMac_27\\.0\\.1_26A434_Restore\\.ipsw['\"]?" macGuestYaml
          && search "digest: ?['\"]?sha256:2f016638293c3e641b8b25391a76fbc16563b3711915a5551cf8aa0f5598a5c1['\"]?" macGuestYaml;
        "first-login setup is suppressed without host mounts" =
          search "suppressFirstLoginSetup: ?true" macGuestYaml && hasInfix "mounts: []" macGuestYaml;
        "dynamic port forwarding stays ignored by the catch-all rule" =
          search "[[:space:]]*guestIP: ?['\"]?0\\.0\\.0\\.0['\"]?" macGuestYaml
          && search "[[:space:]]*guestIPMustBeZero: ?false" macGuestYaml
          && search "[[:space:]]*proto: ?['\"]?any['\"]?" macGuestYaml
          && search "[[:space:]]*ignore: ?true" macGuestYaml;
        "the guest does not enable containerd" = !(search "containerd:" macGuestYaml);
      };
    }
    {
      name = "supervisor creates the instance on first run";
      type = "assertions";
      assertions = {
        "the supervisor exports the standalone LIMA_HOME" =
          hasInfix "export LIMA_HOME=${macGuestLimaHome}" macGuestSupervisorText;
        "the supervisor lists the instance before creating it" =
          hasInfix "if ! limactl list --json \"$name\" >/dev/null 2>&1; then" macGuestSupervisorText;
        "the supervisor creates a missing instance from the rendered config" =
          hasInfix "limactl --tty=false create --name=\"$name\" \"$config\"" macGuestSupervisorText;
        "the supervisor starts the instance in the foreground" =
          hasInfix "exec limactl --tty=false start --foreground \"$name\"" macGuestSupervisorText;
      };
    }
    {
      name = "forward agent renders the SSH forward command";
      type = "assertions";
      assertions = {
        "the forward agent uses the Lima SSH config" =
          hasInfix "ssh -F \"$LIMA_HOME/mac-builder/ssh.config\"" macGuestForwardText;
        "the forward fails on a broken forward" = hasInfix "ExitOnForwardFailure=yes" macGuestForwardText;
        "the forward stays in the foreground without a remote command" =
          search "(^| )-N( |$)" macGuestForwardText;
        "the forward exposes the guest SSH port" =
          search "-L [^[:space:]]*:2222:127\\.0\\.0\\.1:22" macGuestForwardText;
      };
    }
    {
      name = "personal host enables the guest and keeps the fabro instance";
      type = "assertions";
      assertions = {
        "the personal Mac guest is enabled under the baseline name" =
          personalMacGuest.enable && personalMacGuest.name == "mac-builder";
        "the personal host registers both Mac guest agents" =
          personal.launchd.agents ? lima-mac-builder
          && personal.launchd.agents ? lima-mac-builder-forward
          && personal.launchd.agents.lima-mac-builder.config.Label == "dev.dwsr.lima-mac-builder"
          &&
            personal.launchd.agents.lima-mac-builder-forward.config.Label
            == "dev.dwsr.lima-mac-builder-forward";
        "the personal Mac guest YAML keeps the Darwin contract" =
          search "os: ?Darwin" personalMacGuestYaml
          && search "vmType: ?['\"]?vz['\"]?" personalMacGuestYaml
          && search "suppressFirstLoginSetup: ?true" personalMacGuestYaml
          && hasInfix "mounts: []" personalMacGuestYaml
          && search "[[:space:]]*guestIPMustBeZero: ?false" personalMacGuestYaml
          && search "[[:space:]]*proto: ?['\"]?any['\"]?" personalMacGuestYaml
          && search "[[:space:]]*ignore: ?true" personalMacGuestYaml
          && !(search "containerd:" personalMacGuestYaml);
        "the personal Fabro Lima instance stays enabled" =
          personalLima.enable
          && personalLima.hostname == "fabro"
          && personalLima.guestSystem == "fabro-vm"
          && personal.launchd.agents ? lima-fabro;
        "the personal Fabro Lima YAML keeps hostname, podman, and mount wiring" =
          search "echo ?['\"]?fabro['\"]? ?>>?/proc/sys/kernel/hostname" personalLimaYaml
          && hasInfix "usermod -aG podman" personalLimaYaml
          && search "location: ?['\"]?~/\\.local/state/fabro['\"]?" personalLimaYaml
          && search "[[:space:]]*guestIPMustBeZero: ?false" personalLimaYaml
          && search "[[:space:]]*proto: ?['\"]?any['\"]?" personalLimaYaml
          && search "[[:space:]]*ignore: ?true" personalLimaYaml;
      };
    }
    {
      name = "personal host enables builder resources without changing its Fabro Lima instance";
      type = "unit";
      expected = {
        deployNotNull = true;
        supervisorNotNull = true;
        builder = {
          enable = true;
          name = "linux-builder";
          guestSystem = "linux-builder";
          cpus = 4;
          memory = "8GiB";
          disk = "128GiB";
          packageName = "lima-2.3.0-beta.1";
          packageMatchesMacGuest = true;
        };
        fabro = {
          enable = true;
          name = "fabro";
          hostname = "fabro";
          guestSystem = "fabro-vm";
          cpus = 8;
          memory = "12GiB";
          disk = "128GiB";
          mounts = [
            {
              location = "~/.local/state/fabro";
              mountPoint = "/var/lib/fabro";
              writable = true;
            }
          ];
          mountTags = [
            {
              mountPoint = "/var/lib/fabro";
              tag = "lima-d479868a8ddc8da2";
            }
          ];
          packageName = "lima-2.3.0-beta.1";
          packageMatchesMacGuest = true;
        };
        agent = {
          label = "dev.dwsr.lima-fabro";
          limaHome = "${personalHome}/.local/state/lima";
          programArgumentEndsWith = true;
        };
      };
      actual = {
        deployNotNull = personalBuilder._deploy != null;
        supervisorNotNull = personalLima._supervisor != null;
        builder = {
          inherit (personalBuilder)
            enable
            name
            guestSystem
            cpus
            memory
            disk
            ;
          packageName = personalBuilder.package.name;
          packageMatchesMacGuest = packageDrv personalBuilder.package == packageDrv personalMacGuest.package;
        };
        fabro = {
          inherit (personalLima)
            enable
            name
            hostname
            guestSystem
            cpus
            memory
            disk
            mounts
            ;
          mountTags = personalLima._mountTags;
          packageName = personalLima.package.name;
          packageMatchesMacGuest = packageDrv personalLima.package == packageDrv personalMacGuest.package;
        };
        agent = {
          label = personal.launchd.agents.lima-fabro.config.Label;
          limaHome = personal.launchd.agents.lima-fabro.config.EnvironmentVariables.LIMA_HOME;
          programArgumentEndsWith = search "lima-fabro-supervisor$" (
            builtins.head personal.launchd.agents.lima-fabro.config.ProgramArguments
          );
        };
      };
    }
  ];
}
