# NixOS host: hephaestus, the physical Beelink Mini S.
#
# The hardware profile, the A/B dm-verity sysupdate disk layout, LUKS +
# first-boot TPM2 enrollment on the state partition, systemd-sysupdate, the
# sops-nix first-boot age key credential install, the nixpkgs minimal profile,
# QEMU binfmt ARM emulation, KVM acceleration, swap/zram tuning for the
# remote-builder role, and the state version; the host's role services/secrets
# have not been decided yet.
#
# The boot chain is not installed by NixOS: the signed systemd-boot binaries,
# loader.conf and boot-counted UKIs are produced outside (the UKIs carry the
# per-artifact verity roothash and partition UUIDs) and land on the ESP via
# the update artifacts. Secure Boot keys are generated with sbctl and enrolled
# from the firmware setup console; see the sysupdate transfer notes below.
{
  config,
  modulesPath,
  ...
}:
{
  imports = [
    (modulesPath + "/profiles/minimal.nix")
    ../hardware/beelink-mini-s
    ../hardware/binfmt.nix
    ../hardware/kvm.nix
    ../hardware/sysupdate-layout.nix
    ../hardware/luks-tpm2-enroll.nix
    ../hardware/sops-nix-credential.nix
  ];

  system.stateVersion = "26.11";
  networking.hostName = "hephaestus";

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

  # SSH is enabled for administration; the recovery account is explicitly
  # denied. Host keys live on the encrypted state partition (`/var`) so they
  # survive reboots.
  services.openssh = {
    enable = true;
    hostKeys = [
      {
        type = "rsa";
        bits = 4096;
        path = "/var/lib/ssh/ssh_host_rsa_key";
      }
      {
        type = "ed25519";
        path = "/var/lib/ssh/ssh_host_ed25519_key";
      }
      {
        type = "mldsa44-ed25519";
        path = "/var/lib/ssh/ssh_host_mldsa44_ed25519_key";
      }
    ];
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

  nix.settings.max-jobs = 2;
  nix.settings.cores = 2;

  # IMAGE_VERSION feeds `%A` in sysupdate's ProtectVersion, so the running
  # system's slot (`nixos_<label>`) is never overwritten or removed.
  system.image.version = config.system.nixos.label;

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
  # file names (`@u`) onto the `_empty` data/verity partitions and relabel them
  # `nixos_<version>` / `nixos_<version>_verity`; `30-uki` runs last so the
  # UKI is the single boot switch point. The artifact UKI cmdline contract is
  # `roothash=<hex> systemd.verity_root_data=/dev/disk/by-partuuid/<data uuid>
  # systemd.verity_root_hash=/dev/disk/by-partuuid/<hash uuid> rootfstype=ext4`:
  # with `roothash=` on the cmdline there is no `root=` at all —
  # systemd-veritysetup-generator assembles `/dev/mapper/root`,
  # fstab-generator mounts it as /sysroot, the initrd prepares the persistent
  # state directories, and boot counting falls back to the previous UKI if the
  # new root fails to verify. `hephaestus-image` writes these three compressed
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
          MatchPattern = "nixos_@v_verity";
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
          MatchPattern = "nixos_@v";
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
    "d /var/lib/sysupdate 0755 root root -"
    "d /var/home 0755 root root -"
    "d /var/roothome 0700 root root -"
    "d /var/etc 0755 root root -"
    "d /var/tmp 1777 root root -"
  ];
}
