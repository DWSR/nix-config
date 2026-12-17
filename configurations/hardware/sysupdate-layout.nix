# GPT layout for a physical host that boots A/B system images with
# systemd-sysupdate:
#
#   esp      vfat  512M   /boot   systemd-boot/Lanzaboote, kernels, initrds
#   nixos-a  LUKS2 ext4 16G (root) active system, picked by gpt-auto
#   nixos-b  LUKS2 ext4 16G -      sysupdate target, empty slot
#   state    LUKS2 ext4 rest /var  persistent state (/dev/mapper/crypt-state)
#
# Root partition labels follow the sysupdate convention: the running slot
# carries `nixos_<version>` (version = the image/system label) and the free
# slot carries `_empty`, which is what systemd-sysupdate treats as a
# candidate target and relabels to `nixos_<new version>` once written. Root
# discovery is systemd-gpt-auto (`boot.initrd.systemd.root = "gpt-auto"`):
# it ignores `_empty` partitions and, among root-x86-64 partitions, picks
# the highest version label, so whichever slot sysupdate wrote boots next
# without any static mount entry. It unlocks the chosen LUKS root as
# `/dev/mapper/root`, which is why there is no `/` fileSystem and no
# `crypt-a` crypttab entry here. Both roots keep a fixed GPT partition UUID
# anyway, so external tooling can address a slot by `/dev/disk/by-partuuid`.
# The state partition never changes label or slot.
#
# One layout, two consumers, so an installed disk and a rebuild can never
# describe different partitions:
#
#   * `systemd.repart.partitions` -> the `/etc/repart.d` definitions that
#     `systemd-repart` runs from (image builds and boot-time partition
#     creation/growth); the same partition types are what systemd-sysupdate
#     matches to pick the active and inactive root.
#   * `disko.devices.disk.main` -> `nixos-anywhere --disk main /dev/sdX` /
#     `disko-install`, which creates, formats and mounts the disk. The disko
#     module's own NixOS config derivation is off (`enableConfig = false`);
#     the filesystems and crypttab below are declared here so the root can
#     stay omitted for gpt-auto.
#
# The ESP stays plaintext: the firmware reads it. The three data partitions
# are LUKS2 with the recovery passphrase as their keyslot; TPM2 keyslots are
# enrolled on first boot by `luks-tpm2-enroll.nix`, which needs
# `tpm2-device=auto` to unlock them without a prompt (crypttab below for
# state, the gpt-auto cryptsetup for root).
{
  config,
  lib,
  inputs,
  ...
}:
let
  # Matches the sysupdate transfer's `MatchPattern = "nixos_@v"`; must stay
  # within the 36-character GPT label limit (checked by repart's assertion).
  activeLabel = "nixos_${config.system.nixos.label}";

  # GPT type GUIDs from the Discoverable Partitions Specification, the same
  # types systemd-repart names esp/root-x86-64/var.
  layout = {
    esp = {
      order = "00";
      label = "ESP";
      format = "vfat";
      size = "512M";
      mountpoint = "/boot";
      repartType = "esp";
      diskoType = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
      luks = null;
      partuuid = null;
    };
    nixos-a = {
      order = "10";
      label = activeLabel;
      # Fixed so crypt-a's unlock survives the label being updated by
      # sysupdate on the next slot write.
      partuuid = "6b1f7a2e-4c1d-4a1e-9b3a-000000000001";
      format = "ext4";
      size = "16G";
      mountpoint = "/";
      repartType = "root-x86-64";
      diskoType = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709";
      luks = "crypt-a";
    };
    nixos-b = {
      order = "20";
      # Empty target slot: sysupdate rewrites this label to `nixos_@v` when
      # it installs.
      label = "_empty";
      partuuid = "6b1f7a2e-4c1d-4a1e-9b3a-000000000002";
      format = "ext4";
      size = "16G";
      mountpoint = null;
      repartType = "root-x86-64";
      diskoType = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709";
      luks = "crypt-b";
    };
    state = {
      order = "30";
      label = "state";
      partuuid = null;
      format = "ext4";
      # No upper bound: takes the rest of the disk.
      size = null;
      mountpoint = "/var";
      repartType = "var";
      diskoType = "4D21B016-B534-45C2-A9FB-5C16E091FD2D";
      luks = "crypt-state";
    };
  };

  filesystem = p: {
    type = "filesystem";
    format = p.format;
    mountpoint = p.mountpoint;
  };
in
{
  imports = [ inputs.disko.nixosModules.disko ];

  # The root must stay out of `fileSystems` and `boot.initrd.luks.devices` so
  # gpt-auto can pick and unlock it; disko's derived NixOS config would add
  # both, so it is turned off and the non-root entries are declared here.
  disko.enableConfig = false;

  boot.initrd.systemd.root = "gpt-auto";
  boot.initrd.supportedFilesystems = [ "ext4" ];

  boot.initrd.luks.devices.crypt-state = {
    device = "/dev/disk/by-partlabel/state";
    # SSD: pass TRIM through the mapping.
    allowDiscards = true;
    # The TPM2 keyslot (enrolled on first boot) unlocks without a prompt; a
    # missing token falls back to the passphrase.
    crypttabExtraOpts = [ "tpm2-device=auto" ];
  };

  fileSystems = {
    "/boot" = {
      device = "/dev/disk/by-partlabel/ESP";
      fsType = "vfat";
    };
    "/var" = {
      device = "/dev/mapper/crypt-state";
      fsType = "ext4";
    };
  };

  systemd.repart.enable = true;
  systemd.repart.partitions = lib.listToAttrs (
    lib.mapAttrsToList (name: p: {
      name = "${p.order}-${name}";
      value = {
        Type = p.repartType;
        Format = p.format;
        Label = p.label;
        SizeMinBytes = if p.size == null then "1G" else p.size;
      }
      // lib.optionalAttrs (p.size != null) { SizeMaxBytes = p.size; }
      // lib.optionalAttrs (p.partuuid != null) { UUID = p.partuuid; }
      # repart creates the LUKS2 container when it has to make the partition
      # itself (image builds, later sysupdate/repart provisioning); an
      # existing partition is left alone. The key comes from `--key-file`.
      // lib.optionalAttrs (p.luks != null) { Encrypt = "key-file"; };
    }) layout
  );

  disko.devices.disk.main = {
    type = "disk";
    # Placeholder: `nixos-anywhere --disk main /dev/sdX` (or disko-install)
    # substitutes the target disk at install time.
    device = lib.mkDefault "/dev/sda";
    content = {
      type = "gpt";
      partitions = lib.mapAttrs (_: p: {
        type = p.diskoType;
        label = p.label;
        # Fixed root partition UUIDs keep /dev/disk/by-partuuid stable when
        # sysupdate relabels a slot; state keeps its stable label instead.
        uuid = p.partuuid;
        size = if p.size == null then "100%" else p.size;
        content =
          if p.luks == null then
            filesystem p
          else
            {
              type = "luks";
              name = p.luks;
              # Used by the disko script while installing/mounting.
              settings.allowDiscards = true;
              content = filesystem p;
            };
      }) layout;
    };
  };
}
