# NixOS host: hephaestus, the physical Beelink Mini S.
#
# The hardware profile, the A/B sysupdate disk layout with LUKS + first-boot
# TPM2 enrollment, Lanzaboote on the ESP, systemd-sysupdate, the nixpkgs
# minimal profile, and the state version; the host's role (services, secrets)
# has not been decided yet.
{
  config,
  modulesPath,
  lib,
  inputs,
  ...
}:
{
  imports = [
    (modulesPath + "/profiles/minimal.nix")
    ../hardware/beelink-mini-s
    ../hardware/sysupdate-layout.nix
    ../hardware/luks-tpm2-enroll.nix
    inputs.lanzaboote.nixosModules.lanzaboote
  ];

  system.stateVersion = "26.11";

  # Lanzaboote signs UKIs and installs them via systemd-boot's external loader
  # hook, so the plain systemd-boot install must be off; the generation limit
  # is still read from the systemd-boot options.
  boot.loader = {
    systemd-boot = {
      enable = lib.mkForce false;
      # Bound the generation count so the 512M ESP cannot fill.
      configurationLimit = 3;
    };
    efi.canTouchEfiVariables = true;
  };

  # Keys are generated on first boot if absent; installing the signed artifacts
  # into the firmware (`sbctl enroll-keys`) is still a deliberate manual step,
  # so `autoEnrollKeys` stays off.
  boot.lanzaboote = {
    enable = true;
    pkiBundle = "/var/lib/sbctl";
    autoGenerateKeys.enable = true;
    # Match both lanzaboote's per-generation UKIs (`nixos-generation-*`) and
    # sysupdate's versioned/boot-counted UKIs (`nixos_<version>+3-0.efi`).
    settings.default = "nixos*";
  };

  # The verity root image is immutable; give NixOS a writable tmpfs overlay
  # over it (activation writes /etc there) while all real state lives on the
  # encrypted /var partition.
  boot.kernelParams = [ "systemd.volatile=overlay" ];

  # IMAGE_VERSION feeds `%A` in sysupdate's ProtectVersion, so the running
  # system's slot (`nixos_<label>`) is never overwritten or removed.
  system.image.version = config.system.nixos.label;

  # A/B updates from the state partition's staging directory. Each version is
  # a set of four files:
  #
  #   nixos_<version>_<data uuid>.root      ext4 root image -> root-x86-64 slot
  #   nixos_<version>_<hash uuid>.verity    verity hash tree -> root-verity-uuid
  #   nixos_<version>.efi                   signed UKI -> EFI/Linux (bootcount)
  #
  # `10-root-verity` and `20-root` stamp the UUIDs captured from the source
  # file names (`@u`) onto the `_empty` data/verity partitions and relabel them
  # `nixos_<version>` / `nixos_<version>_verity`; `30-uki` runs last so the
  # UKI is the single boot switch point. The artifact UKI cmdline contract is
  # `roothash=<hex> systemd.verity_root_data=/dev/disk/by-partuuid/<data uuid>
  # systemd.verity_root_hash=/dev/disk/by-partuuid/<hash uuid> rootfstype=ext4
  # systemd.volatile=overlay`: with `roothash=` on the cmdline there is no
  # `root=` at all — systemd-veritysetup-generator assembles
  # `/dev/mapper/root`, fstab-generator mounts it as /sysroot, and boot
  # counting falls back to the previous UKI if the new root fails to verify.
  # Anything that builds, downloads or seeds artifacts is out of scope for
  # now.
  systemd.sysupdate = {
    enable = true;
    transfers = {
      "10-root-verity" = {
        Transfer.ProtectVersion = "%A";
        Source = {
          Type = "regular-file";
          Path = "/var/lib/sysupdate";
          MatchPattern = "nixos_@v_@u.verity";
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
          MatchPattern = "nixos_@v_@u.root";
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
          MatchPattern = "nixos_@v.efi";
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
}
