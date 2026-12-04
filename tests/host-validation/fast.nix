{
  lib,
  self,
  ntlib,
  system,
  ...
}:
let
  inherit (ntlib) asserts;

  evaluates = value: builtins.isString value && value != "";
  pathText = value: builtins.unsafeDiscardStringContext "${value}";

  fabroVm = self.nixosConfigurations.fabro-vm.config;
  fabroVmPackages = map (
    package: package.name or package.pname or ""
  ) fabroVm.environment.systemPackages;

  linuxBuilder = self.nixosConfigurations.linux-builder.config;
  linuxBuilderAuthorizedKeys = linuxBuilder.sops.secrets."builder-authorized-keys";
  linuxBuilderSopsFile = pathText linuxBuilderAuthorizedKeys.sopsFile;
  linuxBuilderSopsContext = builtins.getContext "${linuxBuilderAuthorizedKeys.sopsFile}";
  linuxBuilderSshFirewall = {
    eth0 = linuxBuilder.networking.firewall.interfaces.eth0.allowedTCPPorts or [ ];
    enp0s1 = linuxBuilder.networking.firewall.interfaces.enp0s1.allowedTCPPorts or [ ];
  };

  macBuilder = self.darwinConfigurations.mac-builder.config;
  macBuilderUser = macBuilder.users.users.nix-builder;
  macBuilderSecret = macBuilder.sops.secrets."builder-authorized-keys";
  macBuilderSopsFile = pathText macBuilder.sops.defaultSopsFile;

  personal = self.darwinConfigurations."Brandons-MacBook-Pro".config;
  personalHm = personal.home-manager.users.brandonmcnama;
  lima = personalHm.virtualisation.limaVM;
  linuxBuilderVm = personalHm.virtualisation.limaLinuxBuilder;
  macGuest = personalHm.virtualisation.limaMacGuest;
  limaAgentName = "lima-${lima.name}";
  limaAgent = personalHm.launchd.agents.${limaAgentName} or null;
in
{
  suites =
    if system == "aarch64-linux" then
      {
        "fabro-vm" = {
          pos = __curPos;
          tests = [
            {
              name = "fabro-vm package set and toplevel";
              type = "assertions";
              assertions = {
                "fabro-vm toplevel derivation evaluates" = evaluates fabroVm.system.build.toplevel.drvPath;
                "fabro-darwin-build-smoke is installed" =
                  asserts.contains fabroVmPackages "fabro-darwin-build-smoke";
              };
            }
          ];
        };

        "linux-builder" = {
          pos = __curPos;
          tests = [
            {
              name = "linux-builder SSH, boot, and SOPS wiring";
              type = "assertions";
              assertions = {
                "linux-builder toplevel derivation evaluates" =
                  evaluates linuxBuilder.system.build.toplevel.drvPath;
                "SSH is allowed on eth0" = asserts.contains linuxBuilderSshFirewall.eth0 22;
                "SSH is allowed on enp0s1" = asserts.contains linuxBuilderSshFirewall.enp0s1 22;
                "GRUB keeps the current and previous generation" =
                  asserts.eq 2 linuxBuilder.boot.loader.grub.configurationLimit;
                "the SOPS source retains derivation context" = asserts.that (
                  builtins.length (builtins.attrNames linuxBuilderSopsContext) > 0
                ) "the builder-authorized-keys SOPS file must be a derivation input, not a bare string";
                "the SOPS source is the selected manifest or the evaluation fallback" =
                  asserts.that
                    (
                      lib.hasInfix "remote-builder.linux-builder.yaml" linuxBuilderSopsFile
                      || lib.hasInfix "linux-builder-unprovisioned-secrets.yaml" linuxBuilderSopsFile
                    )
                    "expected secrets/remote-builder.linux-builder.yaml or the empty evaluation-only manifest, got ${linuxBuilderSopsFile}";
              };
            }

            {
              name = "linux-builder systemd dependency chain";
              type = "assertions";
              assertions = {
                "sshd requires builder-authorized-keys" =
                  asserts.contains linuxBuilder.systemd.services.sshd.requires "builder-authorized-keys.service";
                "sshd starts after builder-authorized-keys" =
                  asserts.contains linuxBuilder.systemd.services.sshd.after "builder-authorized-keys.service";
                "builder-authorized-keys requires sops-install-secrets" =
                  asserts.contains linuxBuilder.systemd.services.builder-authorized-keys.requires "sops-install-secrets.service";
                "builder-authorized-keys runs before sshd" =
                  asserts.contains linuxBuilder.systemd.services.builder-authorized-keys.before "sshd.service";
              };
            }
          ];
        };
      }
    else if system == "aarch64-darwin" then
      {
        "mac-builder" = {
          pos = __curPos;
          tests = [
            {
              name = "mac-builder host evaluation";
              type = "assertions";
              assertions = {
                "mac-builder toplevel derivation evaluates" = evaluates macBuilder.system.build.toplevel.drvPath;
                "mac-builder evaluates as aarch64-darwin" =
                  asserts.eq "aarch64-darwin" macBuilder.nixpkgs.hostPlatform.system;
                "nix-builder is trusted for remote builds" =
                  asserts.contains macBuilder.nix.settings.trusted-users "nix-builder";
                "OpenSSH is enabled" = asserts.eq true macBuilder.services.openssh.enable;
                "password authentication is disabled" =
                  asserts.that (lib.hasInfix "PasswordAuthentication no" macBuilder.services.openssh.extraConfig) "expected sshd PasswordAuthentication no, got ${macBuilder.services.openssh.extraConfig}";
                "nix-builder is the expected non-admin account" =
                  asserts.eq
                    {
                      name = "nix-builder";
                      uid = 502;
                      gid = 20;
                      isHidden = true;
                      createHome = true;
                      home = "/Users/nix-builder";
                      shell = "/bin/zsh";
                    }
                    {
                      inherit (macBuilderUser)
                        name
                        uid
                        gid
                        isHidden
                        createHome
                        home
                        shell
                        ;
                    };
                "nix-builder has no admin groups" =
                  asserts.that
                    (
                      !(builtins.elem "admin" (macBuilderUser.extraGroups or [ ]))
                      && !(builtins.elem "wheel" (macBuilderUser.extraGroups or [ ]))
                    )
                    "nix-builder must not be in admin or wheel: ${builtins.toJSON (macBuilderUser.extraGroups or [ ])}";
                "automatic garbage collection is enabled" = asserts.eq true macBuilder.nix.gc.automatic;
                "garbage collection runs weekly at 03:15" = asserts.that (
                  macBuilder.nix.gc.interval.Weekday == 0
                  && macBuilder.nix.gc.interval.Hour == 3
                  && macBuilder.nix.gc.interval.Minute == 15
                ) "expected Weekday=0 Hour=3 Minute=15, got ${builtins.toJSON macBuilder.nix.gc.interval}";
                "garbage collection keeps seven days" =
                  asserts.eq "--delete-older-than 7d" macBuilder.nix.gc.options;
                "builder-authorized-keys is a SOPS secret" =
                  asserts.eq
                    {
                      mode = "0644";
                      owner = "root";
                      group = "wheel";
                    }
                    {
                      inherit (macBuilderSecret)
                        mode
                        owner
                        group
                        ;
                    };
                "mac-builder uses its encrypted SOPS manifest" =
                  asserts.that (lib.hasSuffix "remote-builder.mac-builder.yaml" macBuilderSopsFile) "expected remote-builder.mac-builder.yaml, got ${macBuilderSopsFile}";
                "mac-builder does not import Lima wiring" = asserts.that (
                  !(macBuilder ? virtualisation.limaVM) && !(macBuilder ? virtualisation)
                ) "mac-builder must not depend on the personal host's Lima modules";
              };
            }
          ];
        };

        "Brandons-MacBook-Pro" = {
          pos = __curPos;
          tests = [
            {
              name = "personal host Lima and builder wiring";
              type = "assertions";
              assertions = {
                "personal toplevel derivation evaluates" = evaluates personal.system.build.toplevel.drvPath;
                "Lima deploy and supervisor are wired" = asserts.that (
                  lima._deploy != null && lima._supervisor != null
                ) "expected both limaVM._deploy and limaVM._supervisor to be set";
                "Fabro Lima instance keeps its identity and resources" =
                  asserts.eq
                    {
                      enable = true;
                      name = "fabro";
                      hostname = "fabro";
                      guestSystem = "fabro-vm";
                      cpus = 8;
                      memory = "12GiB";
                      disk = "128GiB";
                    }
                    {
                      inherit (lima)
                        enable
                        name
                        hostname
                        guestSystem
                        cpus
                        memory
                        disk
                        ;
                    };
                "Fabro state is the only Lima mount" = asserts.eq [
                  {
                    location = "~/.local/state/fabro";
                    mountPoint = "/var/lib/fabro";
                    writable = true;
                  }
                ] lima.mounts;
                "Fabro mount tag stays stable" = asserts.eq [
                  {
                    mountPoint = "/var/lib/fabro";
                    tag = "lima-d479868a8ddc8da2";
                  }
                ] lima._mountTags;
                "Linux builder Lima instance is wired" =
                  asserts.eq
                    {
                      enable = true;
                      name = "linux-builder";
                      guestSystem = "linux-builder";
                      cpus = 4;
                      memory = "8GiB";
                      disk = "128GiB";
                    }
                    {
                      inherit (linuxBuilderVm)
                        enable
                        name
                        guestSystem
                        cpus
                        memory
                        disk
                        ;
                    };
                "the builder and Fabro guest share the mac guest package" =
                  asserts.eq (pathText macGuest.package.drvPath) (pathText lima.package.drvPath);
                "the Linux builder guest shares the mac guest package" =
                  asserts.eq (pathText macGuest.package.drvPath) (pathText linuxBuilderVm.package.drvPath);
                "the Fabro launchd agent points at the supervisor" = asserts.that (
                  limaAgent != null
                  && limaAgent.config.Label == "dev.dwsr.lima-fabro"
                  && limaAgent.config.EnvironmentVariables.LIMA_HOME == "/Users/brandonmcnama/.local/state/lima"
                  && lib.hasSuffix "lima-fabro-supervisor" (builtins.head limaAgent.config.ProgramArguments)
                ) "expected the personal host to install the lima-fabro launchd agent";
              };
            }
          ];
        };
      }
    else
      { };
}
