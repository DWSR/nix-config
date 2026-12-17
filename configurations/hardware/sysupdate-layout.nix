# GPT layout for a physical host that boots A/B dm-verity system images with
# systemd-sysupdate:
#
#   esp            vfat  512M  /boot   Lanzaboote UKIs, signed kernels/initrds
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
# One layout, two consumers:
#
#   * `systemd.repart.partitions` -> the `/etc/repart.d` definitions that
#     `systemd-repart` uses to carve an empty disk (or an image): root slots
#     are raw `_empty` placeholders, sysupdate fills them with artifacts.
#   * `disko.devices.disk.main` -> the same slots plus the state LUKS
#     filesystem, for `disko-install`-style provisioning of everything the
#     artifacts do not carry (disko has no dm-verity support, so the root
#     slots stay raw until sysupdate writes them).
{
  config,
  lib,
  inputs,
  ...
}:
let
  rootType = "root-x86-64";
  rootVerityType = "root-x86-64-verity";

  # GPT type GUIDs from the Discoverable Partitions Specification, the same
  # types systemd-repart names esp/root-x86-64/root-verity-x86-64/var.
  rootGuid = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709";
  rootVerityGuid = "2C7357ED-EBD2-46D9-AEC1-23D437EC2BF5";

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
    };
    nixos-a = {
      order = "10";
      label = "_empty";
      format = null;
      size = "16G";
      mountpoint = null;
      repartType = rootType;
      diskoType = rootGuid;
      luks = null;
    };
    nixos-a-verity = {
      order = "11";
      label = "_empty";
      format = null;
      size = "512M";
      mountpoint = null;
      repartType = rootVerityType;
      diskoType = rootVerityGuid;
      luks = null;
    };
    nixos-b = {
      order = "20";
      label = "_empty";
      format = null;
      size = "16G";
      mountpoint = null;
      repartType = rootType;
      diskoType = rootGuid;
      luks = null;
    };
    nixos-b-verity = {
      order = "21";
      label = "_empty";
      format = null;
      size = "512M";
      mountpoint = null;
      repartType = rootVerityType;
      diskoType = rootVerityGuid;
      luks = null;
    };
    state = {
      order = "30";
      label = "state";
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

  # The root is a verity mapper set up from the UKI cmdline, so it must stay
  # out of `fileSystems` and `boot.initrd.luks.devices`; disko's derived
  # config is off and the non-root entries are declared here.
  disko.enableConfig = false;

  # Mount the verity root from `roothash=`/`systemd.verity_root_data=` on the
  # UKI cmdline and `systemd.volatile=overlay` (the systemd-volatile-root
  # service in the initrd overlays the read-only root with a tmpfs so NixOS
  # activation can populate /etc).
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
        size = if p.size == null then "100%" else p.size;
        # Root slots stay raw placeholders until sysupdate writes the verity
        # data/hash artifacts into them; state and ESP are provisioned here.
        content =
          if p.luks != null then
            {
              type = "luks";
              name = p.luks;
              # Used by the disko script while installing/mounting.
              settings.allowDiscards = true;
              content = filesystem p;
            }
          else if p.format != null then
            filesystem p
          else
            null;
      }) layout;
    };
  };
}
