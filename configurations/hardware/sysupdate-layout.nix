# GPT layout for a physical host that boots A/B dm-verity system images with
# systemd-sysupdate:
#
#   esp            vfat  512M  /boot   signed systemd-boot + boot-counted UKIs
#   nixos-a        raw   16G           root data slot A (read-only ext4 image)
#   nixos-a-verity raw   512M          dm-verity hash tree for slot A
#   nixos-b        raw   16G           root data slot B
#   nixos-b-verity raw   512M          dm-verity hash tree for slot B
#   state          LUKS2 ext4 64M /var persistent state, build scratch image,
#                                         swapfile (/dev/mapper/crypt-state)
#                                         (min size; boot repart grows it)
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
#   rootfstype=ext4
#
# and the artifact file names carry those partition UUIDs (`@u`) so sysupdate
# stamps them onto the target partitions it fills. `root=`, `root=gpt-auto`
# and `boot.initrd.luks.devices` all stay out of the root path: with
# `roothash=` on the cmdline, systemd-veritysetup-generator sets up
# `/dev/mapper/root` and systemd-fstab-generator mounts it as `/sysroot`.
#
# The immutable root needs a writable upper for activation and builds. The
# initrd (`initrd-scratch-overlay.service`) mounts the encrypted state
# partition, re-formats a fixed-size scratch ext4 image on it every boot, and
# overlays `/sysroot` with that fresh scratch as the upper layer. All mutable
# state lives on the state partition, while the executable base stays the
# verified verity image (the scratch filesystem is discarded on reboot).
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
  pkgs,
  ...
}:
let
  layout = {
    esp = {
      order = "00";
      label = "ESP";
      format = "vfat";
      sizeMin = "512M";
      sizeMax = "512M";
      repartType = "esp";
      luks = null;
    };
    nixos-a = {
      order = "10";
      label = "_empty";
      format = null;
      sizeMin = "16G";
      sizeMax = "16G";
      repartType = "root-x86-64";
      luks = null;
    };
    nixos-a-verity = {
      order = "11";
      label = "_empty";
      format = null;
      sizeMin = "512M";
      sizeMax = "512M";
      repartType = "root-x86-64-verity";
      luks = null;
    };
    nixos-b = {
      order = "20";
      label = "_empty";
      format = null;
      sizeMin = "16G";
      sizeMax = "16G";
      repartType = "root-x86-64";
      luks = null;
    };
    nixos-b-verity = {
      order = "21";
      label = "_empty";
      format = null;
      sizeMin = "512M";
      sizeMax = "512M";
      repartType = "root-x86-64-verity";
      luks = null;
    };
    state = {
      order = "30";
      label = "state";
      format = "ext4";
      # Flash images start with the smallest state partition repart can
      # format (LUKS2 metadata + minimal ext4); boot-time repart grows it to
      # fill the real disk before cryptsetup opens it.
      sizeMin = "64M";
      sizeMax = null;
      repartType = "var";
      luks = "crypt-state";
    };
  };
in
{
  # The root is a verity mapper set up from the UKI cmdline, so it stays out
  # of `fileSystems` and `boot.initrd.luks.devices`; only the ESP and the
  # persistent state partition are declared there.
  # Stage2 mounts the ESP at /boot; load vfat explicitly so mount does not
  # depend on kernel request_module before activation has configured modprobe.
  boot.kernelModules = [
    "vfat"
    "nls_cp437"
    "nls_iso8859-1"
  ];

  boot.initrd = {
    supportedFilesystems = [ "ext4" ];
    # loop backs the state scratch image; overlay merges it over /sysroot.
    availableKernelModules = [ "loop" "overlay" ];
    kernelModules = [ "loop" "overlay" ];
  };

  boot.initrd.systemd = {
    root = null;
    dmVerity.enable = true;
    initrdBin = [ pkgs.e2fsprogs ];
    storePaths = [ "${config.boot.initrd.systemd.package}/lib/systemd/systemd-growfs" ];
    extraBin = {
      losetup = "${config.boot.initrd.systemd.package.util-linux}/bin/losetup";
      systemd-growfs = "${config.boot.initrd.systemd.package}/lib/systemd/systemd-growfs";
    };
    # Grow the minimal state partition to the real disk before cryptsetup
    # opens it; the first boot of a minimal flash image has nothing else to
    # resize with.
    repart.enable = true;
    services.systemd-repart.before = [ "systemd-cryptsetup@crypt-state.service" ];
    services.initrd-scratch-overlay = {
      description = "Mount fresh state scratch and overlay the immutable root";
      unitConfig = {
        DefaultDependencies = false;
      };
      after = [
        "systemd-modules-load.service"
        "systemd-repart.service"
        "cryptsetup.target"
        "sysroot.mount"
      ];
      requires = [
        "sysroot.mount"
        "systemd-repart.service"
      ];
      before = [
        "initrd-root-fs.target"
        "initrd-find-nixos-closure.service"
        "initrd-nixos-activation.service"
        "shutdown.target"
        # The overlay must be in place before the real root's /run and /var
        # mounts stack on top of it; otherwise the overlay hides them and the
        # initrd udev database + decrypted state mount never reach stage 2.
        "sysroot-run.mount"
        "sysroot-var.mount"
      ];
      conflicts = [ "shutdown.target" ];
      wantedBy = [ "initrd-root-fs.target" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        set -euo pipefail

        state_root=/run/state
        scratch_img="$state_root/lib/volatile-scratch.img"
        scratch_root=/run/scratch

        mkdir -p "$state_root"
        mount -t ext4 -o rw,noatime /dev/mapper/crypt-state "$state_root"

        # Boot repart grew the partition; grow the LUKS mapping and ext4 to
        # the full partition before asking for a 16G scratch image inside it.
        systemd-growfs "$state_root"
        mkdir -p "$state_root/lib"

        # Fixed-size, bounded upper filesystem; recreated fresh every boot.
        truncate -s 16G "$scratch_img"
        mkfs.ext4 -q -F -L nixos-scratch \
          -E lazy_itable_init=1,lazy_journal_init=1 \
          "$scratch_img"

        mkdir -p "$scratch_root"
        loop_dev="$(losetup --find --show "$scratch_img")"
        mount -t ext4 -o rw,noatime "$loop_dev" "$scratch_root"
        mkdir -p "$scratch_root/upper" "$scratch_root/work"

        # Preserve the original root partition for sysupdate/repart, which
        # cannot see the verity root through the overlay.
        root_data=
        for arg in $(</proc/cmdline); do
          case "$arg" in
            systemd.verity_root_data=*) root_data="''${arg#*=}" ;;
          esac
        done
        if [ -z "$root_data" ]; then
          echo "initrd-scratch-overlay: no systemd.verity_root_data= on cmdline" >&2
          exit 1
        fi
        mkdir -p /run/systemd
        ln -sfn "$root_data" /run/systemd/volatile-root

        mount -t overlay overlay \
          -o "lowerdir=/sysroot,upperdir=$scratch_root/upper,workdir=$scratch_root/work" \
          /sysroot
      '';
    };
  };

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
        SizeMinBytes = p.sizeMin;
      }
      // lib.optionalAttrs (p.sizeMax != null) { SizeMaxBytes = p.sizeMax; }
      // lib.optionalAttrs (p.format != null) { Format = p.format; }
      # repart creates the LUKS2 container when it has to make the partition
      # itself; an existing partition is left alone. The key comes from
      # `--key-file`.
      // lib.optionalAttrs (p.luks != null) { Encrypt = "key-file"; };
    }) layout
  );
}
