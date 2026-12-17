# GPT layout for a physical host that boots A/B dm-verity system images with
# systemd-sysupdate:
#
#   esp            vfat  512M  /boot   signed systemd-boot + boot-counted UKIs
#   nixos-a        raw   16G           root data slot A (read-only ext4 image)
#   nixos-a-verity raw   512M          dm-verity hash tree for slot A
#   nixos-b        raw   16G           root data slot B
#   nixos-b-verity raw   512M          dm-verity hash tree for slot B
#   state          LUKS2 ext4 rest /var persistent state (/dev/mapper/crypt-state)
#
# The root slots are immutable dm-verity pairs: sysupdate writes a plain
# ext4 image into a `root-x86-64` partition and its verity hash tree into the
# sibling `root-verity-x86-64` partition, both labelled `nixos_<version>` /
# `nixos_<version>_verity` (empty candidate slots are `_empty`). Integrity is
# anchored in the signed UKI: each artifact's UKI cmdline carries
#
#   roothash=<hex>
#   systemd.verity_root_data=/dev/disk/by-partuuid/<data partition UUID>
#   systemd.verity_root_hash=/dev/disk/by-partuuid/<hash partition UUID>
#   rootfstype=ext4 systemd.volatile=overlay
#
# and the artifact file names carry those partition UUIDs (`@u`) so sysupdate
# stamps them onto the target partitions it fills. `root=`, `root=gpt-auto`
# and `boot.initrd.luks.devices` all stay out of the root path: with
# `roothash=` on the cmdline, systemd-veritysetup-generator sets up
# `/dev/mapper/root`, systemd-fstab-generator mounts it as `/sysroot`, and
# `systemd.volatile=overlay` gives NixOS the writable tmpfs overlay root it
# needs for activation while the disk image stays read-only and verified
# (all mutable state lives on `state` under /var).
#
# `state` stays LUKS2 with the recovery passphrase as its keyslot; TPM2
# enrollment happens on first boot via `luks-tpm2-enroll.nix` (the existing
# ESP-credential tofu workflow), and the crypttab `tpm2-device=auto` option
# makes later boots prompt-free.
#
# The single consumer is `systemd.repart.partitions` -> the `/etc/repart.d`
# definitions that `systemd-repart` uses to carve an empty disk (or the base
# disk image): root slots are raw `_empty` placeholders, sysupdate fills them
# with the verity artifacts, and state gets the LUKS container.
{
  config,
  lib,
  ...
}:
let
  layout = {
    esp = {
      order = "00";
      label = "ESP";
      format = "vfat";
      size = "512M";
      repartType = "esp";
      luks = null;
    };
    nixos-a = {
      order = "10";
      label = "_empty";
      format = null;
      size = "16G";
      repartType = "root-x86-64";
      luks = null;
    };
    nixos-a-verity = {
      order = "11";
      label = "_empty";
      format = null;
      size = "512M";
      repartType = "root-x86-64-verity";
      luks = null;
    };
    nixos-b = {
      order = "20";
      label = "_empty";
      format = null;
      size = "16G";
      repartType = "root-x86-64";
      luks = null;
    };
    nixos-b-verity = {
      order = "21";
      label = "_empty";
      format = null;
      size = "512M";
      repartType = "root-x86-64-verity";
      luks = null;
    };
    state = {
      order = "30";
      label = "state";
      format = "ext4";
      # No upper bound: takes the rest of the disk.
      size = null;
      repartType = "var";
      luks = "crypt-state";
    };
  };
in
{
  # The root is a verity mapper set up from the UKI cmdline, so it stays out
  # of `fileSystems` and `boot.initrd.luks.devices`; only the ESP and the
  # persistent state partition are declared there.
  boot.initrd.systemd = {
    root = null;
    dmVerity.enable = true;
    additionalUpstreamUnits = [ "systemd-volatile-root.service" ];
    storePaths = [ "${config.boot.initrd.systemd.package}/lib/systemd/systemd-volatile-root" ];
  };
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
        Label = p.label;
        SizeMinBytes = if p.size == null then "1G" else p.size;
      }
      // lib.optionalAttrs (p.size != null) { SizeMaxBytes = p.size; }
      // lib.optionalAttrs (p.format != null) { Format = p.format; }
      # repart creates the LUKS2 container when it has to make the partition
      # itself; an existing partition is left alone. The key comes from
      # `--key-file`.
      // lib.optionalAttrs (p.luks != null) { Encrypt = "key-file"; };
    }) layout
  );
}
