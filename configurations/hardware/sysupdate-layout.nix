# GPT layout for a physical host that boots A/B system images with
# systemd-sysupdate:
#
#   esp      vfat  512M   /boot   systemd-boot, kernels, initrds
#   nixos-a  ext4  16G    /       active system
#   nixos-b  ext4  16G    -       sysupdate target, formatted but unmounted
#   state    ext4  rest   /var    persistent state
#
# One layout, two consumers, so an installed disk and a rebuild can never
# describe different partitions:
#
#   * `systemd.repart.partitions` -> the `/etc/repart.d` definitions that
#     `systemd-repart` runs from (image builds and boot-time partition
#     creation/growth); the same partition types and labels are what
#     systemd-sysupdate matches to pick the active and inactive root.
#   * `disko.devices.disk.main` -> `nixos-anywhere --disk main /dev/sdX` /
#     `disko-install`, which creates, formats and mounts the disk. The disko
#     module also derives `fileSystems` from the mountpoints below.
#
# FDE is deliberately out of scope: when it lands, wrap the nixos-a,
# nixos-b and state contents in disko `luks` and add `Encrypt=` to the
# matching repart entries. Sizes, labels and order stay as they are.
{
  lib,
  inputs,
  ...
}:
let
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
    };
    nixos-a = {
      order = "10";
      label = "nixos-a";
      format = "ext4";
      size = "16G";
      mountpoint = "/";
      repartType = "root-x86-64";
      diskoType = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709";
    };
    nixos-b = {
      order = "20";
      label = "nixos-b";
      format = "ext4";
      size = "16G";
      mountpoint = null;
      repartType = "root-x86-64";
      diskoType = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709";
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
    };
  };
in
{
  imports = [ inputs.disko.nixosModules.disko ];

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
      // lib.optionalAttrs (p.size != null) { SizeMaxBytes = p.size; };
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
        content = {
          type = "filesystem";
          format = p.format;
          mountpoint = p.mountpoint;
        };
      }) layout;
    };
  };
}
