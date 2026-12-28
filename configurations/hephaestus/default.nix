# NixOS host: hephaestus, the physical Beelink Mini S.
#
# The hardware profile, the A/B dm-verity sysupdate disk layout, LUKS +
# first-boot TPM2 enrollment on the state partition, systemd-sysupdate, the
# sops-nix first-boot age key credential install, the nixpkgs minimal profile,
# QEMU binfmt ARM emulation, KVM acceleration, swap/zram tuning for the
# remote-builder role, and the state version. The host carries the portable
# linux-builder role (SSH remote builds over Tailscale) from flakes/builders.
#
# The boot chain is not installed by NixOS: the signed systemd-boot binaries,
# loader.conf and boot-counted UKIs are produced outside (the UKIs carry the
# per-artifact verity roothash and partition UUIDs) and land on the ESP via
# the update artifacts. Secure Boot keys are generated with sbctl and enrolled
# from the firmware setup console; see the sysupdate transfer notes below.
{
  config,
  lib,
  inputs,
  pkgs,
  ...
}:
let
  secretStore = ../../secrets/hephaestus.yaml;
  evaluationOnlyStore = builtins.toFile "hephaestus-unprovisioned-secrets.yaml" "";
  # Interpolate the path so Nix copies the encrypted store into the closure and
  # records it as a derivation input. `toString` yields a string with no store
  # context: the boot-time preStart below would still name the path, but GC
  # would collect it as unreachable and the guest would fail to start sshd on
  # the next boot.
  selectedSopsFile =
    if builtins.pathExists secretStore then "${secretStore}" else evaluationOnlyStore;
  nodeExporterTextfileDir = "/var/lib/node-exporter/textfile";
  secureBootTextfile = pkgs.callPackage ./secure-boot-textfile/package.nix { };
in
{
  imports = [
    ../perlless
    ../hardware/beelink-mini-s
    ../hardware/binfmt.nix
    ../hardware/kvm.nix
    ../hardware/sysupdate-layout.nix
    ../hardware/luks-tpm2-enroll.nix
    ../hardware/sops-nix-credential.nix
    inputs.area-builders.nixosModules.linux-builder
    inputs.sops-nix.nixosModules.default
  ];

  linuxBuilder = {
    hostName = "hephaestus";
    builderUser = "builder";
    # systemd-sysusers only provisions system accounts; keep the builder user
    # non-login-shell normal-home shaped without triggering that assertion.
    builderIsSystemUser = true;
    authorizedKeysPath = "/run/secrets/builder-authorized-keys";
    hostKeyPath = "/run/secrets/builder-ssh-host-key";
    tailscaleTag = "tag:nix-remote-builder";
    tailscaleOAuthPath = "/run/secrets/builder-tailscale-oauth-secret";
    # A physical host keeps its tailnet node and address across restarts and
    # reimages; only disposable Lima guests enroll ephemerally.
    tailscaleEphemeral = false;
  };

  sops = {
    useSystemdActivation = true;
    age = {
      keyFile = "/var/lib/sops-nix/key.txt";
      sshKeyPaths = [ ];
    };
    gnupg.sshKeyPaths = [ ];
    defaultSopsFile = selectedSopsFile;
    secrets = {
      "builder-authorized-keys" = {
        path = "/run/secrets/builder-authorized-keys";
        mode = "0400";
        owner = "root";
        group = "root";
      };
      "builder-ssh-host-key" = {
        path = "/run/secrets/builder-ssh-host-key";
        mode = "0400";
        owner = "root";
        group = "root";
      };
      "builder-tailscale-oauth-secret" = {
        path = "/run/secrets/builder-tailscale-oauth-secret";
        mode = "0400";
        owner = "root";
        group = "root";
      };
      grafana-cloud-otel-username.restartUnits = [ "opentelemetry-collector.service" ];
      grafana-cloud-otel-password.restartUnits = [ "opentelemetry-collector.service" ];
    };
  };

  # On first boot `sops-nix-key-install` materializes the age key from the ESP
  # bootstrap credential before sops-install-secrets decrypts this store.
  systemd.services.sops-install-secrets.after = [ "sops-nix-key-install.service" ];
  systemd.services.sops-install-secrets.preStart = ''
    secret_file=${lib.escapeShellArg selectedSopsFile}
    if [ ! -s "$secret_file" ]; then
      echo "hephaestus: required encrypted SOPS store is missing or empty at $secret_file; provision it before activation (source: secrets/hephaestus.yaml)" >&2
      exit 1
    fi
    if [ ! -s ${lib.escapeShellArg config.sops.age.keyFile} ]; then
      echo "hephaestus: required SOPS age key is missing at ${config.sops.age.keyFile}; provision it before activation" >&2
      exit 1
    fi
  '';

  system.stateVersion = "26.11";
  networking.hostName = "hephaestus";
  # The LAN NICs are DHCP clients managed by systemd-networkd instead of the
  # legacy scripted backend and dhcpcd.
  networking.useNetworkd = true;

  # Image appliance: updates are handled outside the running system, and
  # account state is declared here rather than edited imperatively.
  system.switch.enable = false;
  users.mutableUsers = false;

  # Needed to copy sysupdate artifacts and images to the host from the
  # controlling workstation.
  environment.systemPackages = [ pkgs.rsync ];

  # The image closure is copied from the Mac-hosted Nix store, where
  # use-case-hack renamed colliding terminfo directories (for example
  # x -> x~nix~case~hack~1). Expose those directories under their canonical
  # names so ncurses and pagers such as less can resolve the terminal entry.
  environment.etc."terminfo-case-hack".source = pkgs.runCommand "hephaestus-terminfo-case-hack" { } ''
    mkdir -p "$out"
    shopt -s nullglob
    for dir in ${pkgs.ncurses}/share/terminfo/*~nix~case~hack~*; do
      name="$(basename "$dir")"
      name="''${name%%~nix~case~hack~*}"
      ln -s "$dir" "$out/$name"
    done
  '';
  environment.sessionVariables.TERMINFO_DIRS = [ "/etc/terminfo-case-hack" ];

  # The same Mac-hosted store renames colliding iptables extension modules
  # (for example libxt_mark.so -> libxt_mark.so~nix~case~hack~1). Rebuild the
  # canonical names in tmpfs at boot so iptables can load Tailscale's mark match.
  systemd.services.xtables-case-hack = {
    description = "Restore canonical iptables extension names";
    wantedBy = [ "sysinit.target" ];
    before = [
      "firewall.service"
      "nftables.service"
      "tailscaled.service"
    ];
    after = [ "systemd-modules-load.service" ];
    unitConfig.DefaultDependencies = false;
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
    };
    script = ''
      mkdir -p /run/xtables-case-hack
      for lib in ${pkgs.iptables.lib}/lib/xtables/*; do
        name="$(basename "$lib")"
        ln -sfn "$lib" "/run/xtables-case-hack/''${name%%~nix~case~hack~*}"
      done
    '';
  };
  environment.sessionVariables.XTABLES_LIBDIR = "/run/xtables-case-hack";
  systemd.globalEnvironment.XTABLES_LIBDIR = "/run/xtables-case-hack";

  # Users are created by systemd-sysusers from declarative config; /etc is a
  # symlink into the persistent /var/etc directory, so the account database
  # and machine-id persist on the encrypted state partition.
  systemd.sysusers.enable = true;

  # Console-only recovery account from 1Password `op://Infrastructure/Linux Recovery User`.
  # The fixed SHA-512 crypt hash is declared for systemd-sysusers; the resulting
  # account database lives in the persistent /var/etc directory.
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

  # Primary administration account. systemd-sysusers only manages system
  # accounts, so this uses a system UID/allocation marker while still owning a
  # normal home directory and logging in over SSH with the user's Ed25519 key.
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

  # Existing `wheel` members keep passwordless sudo. `chestnut` is not in
  # wheel; its dedicated rule grants sudo but explicitly requires a password.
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

  # SSH is enabled key-only for the builder and wheel groups; the recovery
  # account is explicitly denied. The OpenSSH host key and authorized client
  # keys come from the sops-protected builder identity materialized at
  # `/run/secrets` before sshd starts; sshd admits only builder and wheel.
  services.openssh = {
    enable = true;
    settings.DenyUsers = [ "chestnut" ];
  };
  systemd.services.sshd-keygen.requires = [ "var.mount" ];
  systemd.services.sshd-keygen.after = [ "var.mount" ];

  # No bootloader is installed or managed by the system: the ESP contents are
  # a signed artifact. Turning GRUB off (its default) is enough; nothing here
  # writes EFI variables or loader entries.
  boot.loader.grub.enable = false;

  # The verity root is immutable, bootc/composefs-style: `/etc`, `/home`,
  # `/root` and `/tmp` are symlinks into the persistent encrypted `/var`
  # state partition; `/opt` stays read-only image content.
  # For the remote-builder role, `/nix/store` and `/nix/var` get writable
  # disk-backed scratch overlays on `/var` that are reset every boot.
  # Swap and compressed zram complement the 8GB of RAM.
  swapDevices = [
    {
      device = "/var/lib/swapfile";
      size = 8192;
      priority = 10;
      # The state partition is LUKS2 without dm-integrity; random per-boot
      # encryption keeps a stale/tampered swapfile from being trusted.
      randomEncryption.enable = true;
    }
  ];

  zramSwap = {
    enable = true;
    priority = 100;
    memoryPercent = 50;
    algorithm = "zstd";
  };

  services.fstrim = {
    enable = true;
    interval = "weekly";
  };

  services.journald.settings.Journal.SystemMaxUse = "500M";

  services.prometheus.exporters.node = {
    enable = true;
    listenAddress = "127.0.0.1";
    extraFlags = [ "--collector.textfile.directory=${nodeExporterTextfileDir}" ];
  };
  services.prometheus.exporters.systemd = {
    enable = true;
    listenAddress = "127.0.0.1";
  };
  services.prometheus.exporters.smartctl = {
    enable = true;
    listenAddress = "127.0.0.1";
    extraFlags = [ "--smartctl.device-exclude=^sdb$" ];
  };
  services.prometheus.exporters.process = {
    enable = true;
    listenAddress = "127.0.0.1";
    settings.process_names = [
      {
        name = "nix-daemon";
        comm = [ "nix-daemon" ];
      }
      {
        name = "sshd";
        comm = [ "sshd" ];
      }
      {
        name = "tailscaled";
        comm = [ "tailscaled" ];
      }
    ];
  };

  # Scrape the local Prometheus exporters and journald, forwarding both
  # metrics and logs to the Grafana Cloud OTLP gateway. The persistent sending
  # queue keeps batches on the encrypted /var state partition across reboots
  # and network/Tailscale outages. systemd copies the root-only SOPS files
  # into the collector's private credential directory at service start.
  services.opentelemetry-collector = {
    enable = true;
    package = pkgs.opentelemetry-collector-contrib;
    settings = {
      extensions = {
        file_storage = {
          directory = "/var/lib/opentelemetry-collector/storage";
          create_directory = true;
        };
        "basic_auth/grafana".client_auth = {
          username_file = "\${env:CREDENTIALS_DIRECTORY}/grafana-username";
          password_file = "\${env:CREDENTIALS_DIRECTORY}/grafana-password";
        };
      };
      receivers = {
        prometheus.config.scrape_configs = [
          {
            job_name = "node";
            scrape_interval = "30s";
            static_configs = [ { targets = [ "127.0.0.1:9100" ]; } ];
          }
          {
            job_name = "systemd";
            scrape_interval = "30s";
            static_configs = [ { targets = [ "127.0.0.1:9558" ]; } ];
          }
          {
            job_name = "smartctl";
            scrape_interval = "30s";
            static_configs = [ { targets = [ "127.0.0.1:9633" ]; } ];
          }
          {
            job_name = "process";
            scrape_interval = "30s";
            static_configs = [ { targets = [ "127.0.0.1:9256" ]; } ];
          }
        ];
        journald = {
          start_at = "end";
        };
      };
      processors = {
        resource_detection = {
          detectors = [ "system" ];
          system = {
            hostname_sources = [ "os" ];
            resource_attributes = {
              "os.type" = {
                enabled = false;
              };
            };
          };
        };
        batch = {
          send_batch_size = 1024;
          timeout = "10s";
        };
      };
      exporters.otlp_http = {
        endpoint = "https://otlp-gateway-prod-ca-east-0.grafana.net/otlp";
        auth.authenticator = "basic_auth/grafana";
        retry_on_failure = {
          enabled = true;
          max_elapsed_time = "0s";
        };
        sending_queue = {
          enabled = true;
          queue_size = 10000;
          storage = "file_storage";
        };
      };
      service = {
        extensions = [
          "file_storage"
          "basic_auth/grafana"
        ];
        pipelines.metrics = {
          receivers = [ "prometheus" ];
          processors = [
            "resource_detection"
            "batch"
          ];
          exporters = [ "otlp_http" ];
        };
        pipelines.logs = {
          receivers = [ "journald" ];
          processors = [
            "resource_detection"
            "batch"
          ];
          exporters = [ "otlp_http" ];
        };
      };
    };
  };
  systemd.services.opentelemetry-collector = {
    # Wait for DHCP/DNS on enp1s0 so the first OTLP export does not hit
    # systemd-resolved before it has an upstream (SERVFAIL -> "server misbehaving").
    after = [
      "sops-install-secrets.service"
      "network-online.target"
    ];
    wants = [ "network-online.target" ];
    requires = [ "sops-install-secrets.service" ];
    serviceConfig = {
      LoadCredential = [
        "grafana-username:${config.sops.secrets.grafana-cloud-otel-username.path}"
        "grafana-password:${config.sops.secrets.grafana-cloud-otel-password.path}"
      ];
      StateDirectoryMode = "0700";
      UMask = "0077";
      # Hardening: the collector only needs loopback/outbound TCP and its
      # state directory, so drop capabilities, devices, namespaces, and most
      # system calls while keeping the persistent queue writable.
      CapabilityBoundingSet = [ "" ];
      LockPersonality = true;
      MemoryDenyWriteExecute = true;
      PrivateDevices = true;
      PrivateTmp = true;
      ProtectClock = true;
      ProtectControlGroups = true;
      ProtectHome = true;
      ProtectHostname = true;
      ProtectKernelLogs = true;
      ProtectKernelModules = true;
      ProtectKernelTunables = true;
      ProtectProc = "invisible";
      ProtectSystem = lib.mkForce "strict";
      RemoveIPC = true;
      RestrictAddressFamilies = [
        "AF_INET"
        "AF_INET6"
        "AF_UNIX"
      ];
      RestrictNamespaces = true;
      RestrictRealtime = true;
      RestrictSUIDSGID = true;
      SystemCallArchitectures = "native";
      # OBI/cilium-ebpf's package init probes bpf() even when OBI is not
      # configured; return EPERM instead of letting seccomp kill with SIGSYS.
      SystemCallErrorNumber = "EPERM";
      SystemCallFilter = [
        "@system-service"
        "~@privileged"
      ];
    };
  };

  systemd.services.secure-boot-textfile = {
    description = "Write UEFI Secure Boot metrics for node_exporter";
    serviceConfig = {
      Type = "oneshot";
      ExecStart = "${lib.getExe secureBootTextfile} --output ${nodeExporterTextfileDir}/secure-boot.prom";
      ProtectSystem = "strict";
      ReadWritePaths = [ nodeExporterTextfileDir ];
      ProtectHome = true;
      PrivateTmp = true;
      NoNewPrivileges = true;
    };
  };
  systemd.timers.secure-boot-textfile = {
    description = "Refresh UEFI Secure Boot metrics for node_exporter";
    wantedBy = [ "timers.target" ];
    timerConfig = {
      OnBootSec = "1min";
      OnUnitActiveSec = "5min";
      Unit = "secure-boot-textfile.service";
    };
  };

  # The immutable image has no Nix channels; disable channel support so the
  # default NIX_PATH does not reference the missing root channels profile.
  # `nixpkgs=flake:nixpkgs` still resolves through the pinned system registry.
  nix.channel.enable = false;

  nix.settings.max-jobs = 2;
  nix.settings.cores = 2;

  # IMAGE_VERSION feeds `%A` in sysupdate's ProtectVersion, so the running
  # system's slot labels are never overwritten or removed.
  system.image.version = config.system.nixos.label;

  # /usr/bin/env is baked into the immutable root image by build-image hephaestus;
  # the upstream activation step cannot write into the read-only verity root.
  system.activationScripts.usrbinenv = lib.mkForce "";

  # A/B updates from the state partition's staging directory. Each version is
  # a set of three files:
  #
  #   nixos_<version>_<data uuid>.root.zst    ext4 root image -> root-x86-64 slot
  #   nixos_<version>_<hash uuid>.verity.zst  verity hash tree -> root-verity-uuid
  #   nixos_<version>.efi.zst                 signed UKI -> EFI/Linux (bootcount)
  #
  # All three are zstd-compressed; systemd-sysupdate decompresses them during install.
  # Uncompressed names are also matched for older artifacts.
  #
  # `10-root-verity` and `20-root` stamp the UUIDs captured from the source
  # file names (`@u`) onto the `_empty` data/verity partitions and label them
  # `v_<version>` / `n_<version>` (legacy `nixos_` labels remain matched);
  # `30-uki` runs last so the
  # UKI is the single boot switch point. The artifact UKI cmdline contract is
  # `roothash=<hex> systemd.verity_root_data=/dev/disk/by-partuuid/<data uuid>
  # systemd.verity_root_hash=/dev/disk/by-partuuid/<hash uuid> rootfstype=ext4`:
  # with `roothash=` on the cmdline there is no `root=` at all —
  # systemd-veritysetup-generator assembles `/dev/mapper/root`,
  # fstab-generator mounts it as /sysroot, the initrd prepares the persistent
  # state directories, and boot counting falls back to the previous UKI if the
  # new root fails to verify. `build-image hephaestus` writes these three compressed
  # artifacts beside the disk image; copy them into `/var/lib/sysupdate` to stage
  # an update.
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
  systemd.tmpfiles.rules = [
    "d /var/lib/node-exporter 0755 root root -"
    "d ${nodeExporterTextfileDir} 0755 root root -"
    "d /var/lib/sysupdate 0755 root root -"
    "d /var/home 0755 root root -"
    "d /var/roothome 0700 root root -"
    "d /var/etc 0755 root root -"
    "d /var/tmp 1777 root root -"
  ];
}
