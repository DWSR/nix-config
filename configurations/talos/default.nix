# Physical x86_64 NixOS host Talos: Beelink U59, A/B dm-verity roots,
# encrypted persistent state, signed boot artifacts, and the iii factory.
{
  config,
  inputs,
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
    ../hardware/luks-tpm2-enroll.nix
    ../hardware/sops-nix-credential.nix
    ../observability.nix
    inputs.sops-nix.nixosModules.default
    inputs.area-fabro-vm.nixosModules.iii
    inputs.area-fabro-vm.nixosModules.iii-software-factory
  ];

  networking.hostName = "talos";
  networking.useNetworkd = true;
  system.stateVersion = "26.11";
  systemd.sysusers.enable = true;

  # Match Hephaestus: chestnut is a console-only recovery account, while the
  # operator can SSH with an Ed25519 key over Tailscale.
  users.groups.chestnut = { };
  users.users.chestnut = {
    description = "Linux recovery user";
    isSystemUser = true;
    group = "chestnut";
    home = "/var/home/chestnut";
    createHome = true;
    useDefaultShell = true;
    initialHashedPassword = "$6$M1nklJ8EV7Ce83zq$wsv54VN.buwdwKYuXMWQM.2cbhdXdGCkEXZ/1skxxsafMdVynGGVtr9iNf2HCW4Twzq8CEn9k60WomE1lXlE4/";
  };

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
  security.sudo.extraRules = [
    {
      users = [ "chestnut" ];
      commands = [
        {
          command = "ALL";
          options = [
            "PASSWD"
            "SETENV"
          ];
        }
      ];
    }
  ];

  services.openssh = {
    enable = true;
    openFirewall = false;
    settings = {
      AllowGroups = [ "wheel" ];
      DenyUsers = [ "chestnut" ];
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

  # The existing iii software-factory modules and the remote LiteLLM worker
  # require the pinned iii package overlay.
  nixpkgs.overlays = [ inputs.area-fabro-vm.overlays.iii ];

  iii.engine.remote = {
    tokenFile = "/var/lib/iii-remote-auth/token";
    exposeFunctions = [
      {
        match = "webhook::ingest";
        namespace = "software-factory";
      }
    ];
  };

  iii.softwareFactory = {
    inherit judgeOpenaiPackage;
    litellmApiUrl = "${litellmApiUrl}/v1/chat/completions";
    inherit litellmDecisionsApiUrl;
  };

  services.tailscale = {
    enable = true;
    authKeyFile = config.sops.secrets.tailscale-oauth-secret.path;
    authKeyParameters = {
      ephemeral = false;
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
      github-token = { };
      tailscale-oauth-secret = { };
    };
    templates = {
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
