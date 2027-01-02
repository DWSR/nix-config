# Physical x86_64 NixOS host Talos: Beelink U59, A/B dm-verity roots,
# encrypted persistent state, signed boot artifacts, and the iii factory.
{
  config,
  inputs,
  outputs,
  lib,
  pkgs,
  ...
}:
let
  litellmApiUrl = "https://litellm.tuxedo-musical.ts.net";
  litellmDecisionsApiUrl = "${litellmApiUrl}/v1/decisions";
  judgeOpenaiPackage = pkgs.judgeOpenAiLitellm.overrideAttrs (old: {
    env = old.env // {
      JUDGE_OPENAI_ENDPOINT = litellmDecisionsApiUrl;
    };
    passthru = old.passthru // {
      endpoint = litellmDecisionsApiUrl;
    };
  });
  secretStore = ../../secrets/Talos.yaml;
  evaluationOnlyStore = builtins.toFile "talos-unprovisioned-secrets.yaml" "";
  selectedSopsFile =
    if builtins.pathExists secretStore then "${secretStore}" else evaluationOnlyStore;
in
{
  imports = [
    ../perlless
    ../hardware/beelink-u59
    ../hardware/sysupdate-layout.nix
    ../hardware/emergency-access.nix
    ../hardware/luks-tpm2-enroll.nix
    ../hardware/sops-nix-credential.nix
    ../observability.nix
    inputs.sops-nix.nixosModules.default
    ../../flake/features/sysupdate-rsync-ingress.nix
    (
      { config, lib, ... }:
      lib.mkIf (config.sysupdateRsyncIngress.enable && config.systemd.sysupdate.enable) {
        systemd.sysupdate.transfers = {
          "10-root-verity".Source.Path = lib.mkForce "${config.sysupdateRsyncIngress.stagingRoot}/ready";
          "20-root".Source.Path = lib.mkForce "${config.sysupdateRsyncIngress.stagingRoot}/ready";
          "30-uki".Source.Path = lib.mkForce "${config.sysupdateRsyncIngress.stagingRoot}/ready";
        };
        systemd.services.systemd-sysupdate-update.unitConfig.RequiresMountsFor = [
          config.sysupdateRsyncIngress.stagingRoot
        ];
        systemd.services.systemd-sysupdated.unitConfig.RequiresMountsFor = [
          config.sysupdateRsyncIngress.stagingRoot
        ];
      }
    )
    inputs.area-fabro-vm.nixosModules.iii
    inputs.area-fabro-vm.nixosModules.iii-software-factory
    inputs.area-fabro-vm.nixosModules.postgres
    inputs.area-litellm.nixosModules.litellm
    inputs.area-litellm.nixosModules.litellm-db
  ];

  networking.hostName = "talos";
  networking.useNetworkd = true;
  system.stateVersion = "26.11";
  systemd.sysusers.enable = true;
  users.mutableUsers = false;

  users.groups.brandonmcnama = { };
  users.users.brandonmcnama = {
    isSystemUser = true;
    group = "brandonmcnama";
    description = "Brandon McNama";
    home = "/var/home/brandonmcnama";
    createHome = true;
    useDefaultShell = true;
    extraGroups = [ "wheel" ];
    openssh.authorizedKeys.keys = [
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJtopEfMT4upVKkHhfZfGQojwVTtzxoTsxFLdMvAgDsl brandonmcnama@outlook.com"
    ];
  };

  security.sudo.wheelNeedsPassword = false;

  sysupdateRsyncIngress = {
    enable = true;
    target = lib.mkDefault "talos";
  };

  services.openssh = {
    enable = true;
    openFirewall = false;
    settings = {
      AllowGroups = [ "wheel" ];
      KbdInteractiveAuthentication = false;
      PasswordAuthentication = false;
      PermitRootLogin = "no";
    };
  };
  networking.firewall.interfaces."${config.services.tailscale.interfaceName}".allowedTCPPorts = [
    22
    443
  ];
  systemd.services.sshd-keygen.requires = [ "var.mount" ];
  systemd.services.sshd-keygen.after = [ "var.mount" ];

  boot.loader.grub.enable = false;
  system.image.version = config.system.nixos.label;
  system.activationScripts.usrbinenv = lib.mkForce "";

  # NixOS does not install or manage the boot chain. The external image flow
  # signs systemd-boot and each UKI with the enrolled Secure Boot keys, as on
  # hephaestus; systemd-sysupdate installs those signed UKIs from /var.
  systemd.sysupdate = {
    enable = true;
    transfers = {
      "10-root-verity" = {
        Transfer.ProtectVersion = "%A";
        Source = {
          Type = "regular-file";
          Path = "/var/lib/sysupdate";
          MatchPattern = "nixos_@v_@u.verity nixos_@v_@u.verity.zst";
        };
        Target = {
          Type = "partition";
          Path = "auto";
          MatchPattern = "v_@v nixos_@v_verity @v";
          MatchPartitionType = "2C7357ED-EBD2-46D9-AEC1-23D437EC2BF5";
          InstancesMax = 2;
        };
      };
      "20-root" = {
        Transfer.ProtectVersion = "%A";
        Source = {
          Type = "regular-file";
          Path = "/var/lib/sysupdate";
          MatchPattern = "nixos_@v_@u.root nixos_@v_@u.root.zst";
        };
        Target = {
          Type = "partition";
          Path = "auto";
          MatchPattern = "n_@v nixos_@v @v";
          MatchPartitionType = "root-x86-64";
          InstancesMax = 2;
        };
      };
      "30-uki" = {
        Transfer.ProtectVersion = "%A";
        Source = {
          Type = "regular-file";
          Path = "/var/lib/sysupdate";
          MatchPattern = "nixos_@v.efi nixos_@v.efi.zst";
        };
        Target = {
          Type = "regular-file";
          Path = "/EFI/Linux";
          PathRelativeTo = "boot";
          MatchPattern = "nixos_@v+@l-@d.efi nixos_@v+@l.efi nixos_@v.efi";
          Mode = "0444";
          TriesLeft = 3;
          TriesDone = 0;
          InstancesMax = 2;
        };
      };
    };
  };

  systemd.tmpfiles.rules = [ "d /var/lib/sysupdate 0755 root root -" ];

  # LiteLLM's Prisma build overlays `pkgs.unstable`; apply the shared
  # unstable package overlay before the area-specific overrides.
  nixpkgs.overlays = [
    outputs.overlays.unstable-packages
    inputs.area-fabro-vm.overlays.iii
    inputs.area-litellm.overlays.litellm-db-unstable
  ];

  iii.engine.remote = {
    tokenFile = "/var/lib/iii-remote-auth/token";
    exposeFunctions = [
      {
        match = "webhook::ingest";
        namespace = "software-factory";
      }
    ];
  };

  fabro.postgres.enable = true;

  iii.softwareFactory = {
    inherit judgeOpenaiPackage;
    litellmApiUrl = "${litellmApiUrl}/v1/chat/completions";
    inherit litellmDecisionsApiUrl;
  };

  services.tailscale = {
    enable = true;
    authKeyFile = config.sops.secrets.tailscale-oauth-secret.path;
    authKeyParameters = {
      ephemeral = true;
      preauthorized = true;
    };
    extraUpFlags = [ "--advertise-tags=tag:iii" ];
    openFirewall = true;
  };

  systemd.services.talos-tailscale-serve = {
    description = "Advertise the iii factory Tailscale Services";
    after = [ "tailscaled-autoconnect.service" ];
    requires = [ "tailscaled-autoconnect.service" ];
    wantedBy = [ "multi-user.target" ];
    serviceConfig = {
      Type = "oneshot";
      Restart = "on-failure";
      RestartSec = 5;
      ExecStart = [
        "${lib.getExe config.services.tailscale.package} serve --service=svc:iii --https=443 http://127.0.0.1:${toString config.iii.engine.remote.port}"
        "${lib.getExe config.services.tailscale.package} serve --service=svc:iii-console --https=443 http://127.0.0.1:3113"
        "${lib.getExe config.services.tailscale.package} serve --service=svc:litellm --https=443 http://127.0.0.1:4000"
      ];
    };
  };

  sops = {
    defaultSopsFile = selectedSopsFile;
    age = {
      keyFile = "/var/lib/sops-nix/key.txt";
      sshKeyPaths = [ ];
    };
    gnupg.sshKeyPaths = [ ];
    secrets = {
      litellm-master-key = { };
      opencode-api-key = { };
      github-token = { };
      tailscale-oauth-secret = { };
      sysupdate-rsync-release-pinned-cert = { };
      sysupdate-rsync-credential = { };
    };
    templates = {
      "litellm-env" = {
        restartUnits = [ "litellm.service" ];
        content = ''
          LITELLM_MASTER_KEY=${config.sops.placeholder.litellm-master-key}
          OPENCODE_API_KEY=${config.sops.placeholder.opencode-api-key}
        '';
      };
      "iii-software-factory-env" = {
        restartUnits = [ "iii-software-factory.service" ];
        content = ''
          OPENAI_API_KEY=${config.sops.placeholder.litellm-master-key}
          GH_TOKEN=${config.sops.placeholder.github-token}
        '';
      };
    };
  };
}
