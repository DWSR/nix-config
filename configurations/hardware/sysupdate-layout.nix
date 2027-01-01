# GPT layout for a physical host that boots A/B dm-verity system images with
# systemd-sysupdate:
#
#   esp            vfat  512M  /boot   signed systemd-boot + boot-counted UKIs
#   nixos-a        raw   8G            root data slot A (read-only ext4 image)
#   nixos-a-verity raw   128M          dm-verity hash tree for slot A
#   nixos-b        raw   8G            root data slot B
#   nixos-b-verity raw   128M          dm-verity hash tree for slot B
#   state          LUKS2 ext4 64M /var persistent state, including /var/etc,
#                                         /var/home, /var/roothome, /var/tmp,
#                                         swapfile (min size; boot repart grows it)
#
# The root slots are immutable dm-verity pairs: sysupdate writes a plain
# ext4 image into a `root-x86-64` partition and its verity hash tree into the
# sibling `root-verity-x86-64` partition. New slots use `n_<version>` /
# `v_<version>` labels to fit GPT limits; legacy `nixos_<version>` /
# `nixos_<version>_verity` labels remain supported. Empty candidate slots are
# `_empty`. Integrity is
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
# The root image is immutable like a bootc/composefs deployment: there is no
# writable root overlay. Persistent mutable state lives on the encrypted state
# partition mounted at `/var`; `/etc`, `/home` and `/root` are relative
# symlinks into `/var/etc`, `/var/home` and `/var/roothome` baked into the root
# image. The initrd (`initrd-state-prepare.service`) grows the state filesystem,
# ensures those directories exist, and creates a disk-backed scratch ext4
# image on the state partition. That scratch filesystem is recreated each boot
# and provides writable overlay uppers for `/nix/store` and `/nix/var`, so the
# host can act as a Nix remote builder without a RAM-bound root overlay; the
# writable store/state is discarded on reboot while the verity image remains
# the immutable lower layer. `/tmp` is a symlink to `/var/tmp` on the state
# partition; `/opt` remains immutable read-only image content.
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
  espLabel = "${config.networking.hostName}-ESP";
  layout = {
    esp = {
      order = "00";
      label = espLabel;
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
      sizeMin = "8G";
      sizeMax = "8G";
      repartType = "root-x86-64";
      luks = null;
    };
    nixos-a-verity = {
      order = "11";
      label = "_empty";
      format = null;
      sizeMin = "128M";
      sizeMax = "128M";
      repartType = "root-x86-64-verity";
      luks = null;
    };
    nixos-b = {
      order = "20";
      label = "_empty";
      format = null;
      sizeMin = "8G";
      sizeMax = "8G";
      repartType = "root-x86-64";
      luks = null;
    };
    nixos-b-verity = {
      order = "21";
      label = "_empty";
      format = null;
      sizeMin = "128M";
      sizeMax = "128M";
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
  # Keep the idempotent migration armed on both hosts. It mutates only state
  # filesystems missing project-quota features; migrated filesystems are left
  # unchanged, including after a normal reboot.
  boot.kernelParams = [ "sysupdate-state-project-quota-migrate=1" ];

  boot.initrd = {
    supportedFilesystems = [ "ext4" ];
    # loop backs the disk-backed Nix store/state scratch; overlay mounts the
    # writable scratch upper over the read-only image store and Nix state.
    availableKernelModules = [
      "loop"
      "overlay"
    ];
    kernelModules = [
      "loop"
      "overlay"
      "quota_v2"
    ];
  };

  boot.initrd.systemd = {
    root = null;
    dmVerity.enable = true;
    initrdBin = [
      pkgs.e2fsprogs
      pkgs.gnugrep
      pkgs.gnused
    ];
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
    services.initrd-state-prepare = {
      description = "Prepare persistent state and disk-backed Nix scratch overlays";
      unitConfig = {
        DefaultDependencies = false;
      };
      # Wait for /var's generated fsck before mounting the same state device.
      after = [
        "systemd-modules-load.service"
        "systemd-repart.service"
        "cryptsetup.target"
        "systemd-fsck@dev-mapper-crypt\\x2dstate.service"
        "sysroot.mount"
      ];
      requires = [
        "sysroot.mount"
        "systemd-repart.service"
        "systemd-fsck@dev-mapper-crypt\\x2dstate.service"
      ];
      before = [
        "initrd-root-fs.target"
        "initrd-find-nixos-closure.service"
        "initrd-nixos-activation.service"
        "shutdown.target"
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
        state_device=/dev/mapper/crypt-state
        scratch_img="$state_root/lib/nix-scratch.img"
        scratch_root=/run/nix-scratch

        # This parameter is present on both hosts so an existing installation
        # or a newly formatted state partition gets project-quota support
        # before /var is mounted. Once the features exist this is a no-op.
        if /bin/grep -qw 'sysupdate-state-project-quota-migrate=1' /proc/cmdline; then
          if [ ! -b "$state_device" ]; then
            echo "state device is not a block device: $state_device" >&2
            exit 1
          fi
          while IFS=' ' read -r mounted_source _; do
            if [ "$mounted_source" = "$state_device" ]; then
              echo "refusing project-quota migration on mounted device: $state_device" >&2
              exit 1
            fi
          done < /proc/mounts

          features="$(${pkgs.e2fsprogs}/bin/tune2fs -l "$state_device" | /bin/sed -n 's/^Filesystem features:[[:space:]]*//p')"
          has_project=0
          has_quota=0
          case " $features " in *' project '*) has_project=1 ;; esac
          case " $features " in *' quota '*) has_quota=1 ;; esac
          if [ "$has_project" -eq 1 ] && [ "$has_quota" -eq 1 ]; then
            echo 'state project-quota features already enabled'
          else
            echo 'enabling ext4 project-quota features on state filesystem'
            if ${pkgs.e2fsprogs}/bin/e2fsck -fp "$state_device"; then
              :
            else
              fsck_status=$?
              if [ "$fsck_status" -gt 1 ]; then
                echo "pre-migration e2fsck failed with status $fsck_status" >&2
                exit "$fsck_status"
              fi
            fi
            ${pkgs.e2fsprogs}/bin/tune2fs -O project,quota -Q prjquota "$state_device"
            features="$(${pkgs.e2fsprogs}/bin/tune2fs -l "$state_device" | /bin/sed -n 's/^Filesystem features:[[:space:]]*//p')"
            case " $features " in *' project '*) ;; *) echo 'project feature missing after migration' >&2; exit 1 ;; esac
            case " $features " in *' quota '*) ;; *) echo 'quota feature missing after migration' >&2; exit 1 ;; esac
            if ${pkgs.e2fsprogs}/bin/e2fsck -fp "$state_device"; then
              :
            else
              fsck_status=$?
              if [ "$fsck_status" -gt 1 ]; then
                echo "post-migration e2fsck failed with status $fsck_status" >&2
                exit "$fsck_status"
              fi
            fi
          fi
        fi

        mkdir -p "$state_root"
        mount -t ext4 -o rw,noatime,prjquota "$state_device" "$state_root"

        # Boot repart grew the partition; grow the LUKS mapping and ext4 to
        # the full partition before mounting /var in stage 2.
        systemd-growfs "$state_root"

        # /etc, /home, /root and /tmp are symlinks into these persistent directories.
        mkdir -p "$state_root/etc" "$state_root/home" "$state_root/roothome" "$state_root/lib" "$state_root/tmp"
        chmod 1777 "$state_root/tmp"

        # Ephemeral disk-backed scratch on the encrypted state partition. The
        # upper filesystems for /nix/store and /nix/var share this image so
        # their lifetimes (and Nix DB/store consistency) match across reboots.
        truncate -s 48G "$scratch_img"
        mkfs.ext4 -q -F -L nix-scratch \
          -E lazy_itable_init=1,lazy_journal_init=1 \
          "$scratch_img"

        mkdir -p "$scratch_root"
        loop_dev="$(losetup --find --show "$scratch_img")"
        mount -t ext4 -o rw,noatime "$loop_dev" "$scratch_root"
        mkdir -p \
          "$scratch_root/store/upper" "$scratch_root/store/work" \
          "$scratch_root/var/upper" "$scratch_root/var/work"

        mount -t overlay overlay \
          -o "lowerdir=/sysroot/nix/store,upperdir=$scratch_root/store/upper,workdir=$scratch_root/store/work" \
          /sysroot/nix/store
        mount -t overlay overlay \
          -o "lowerdir=/sysroot/nix/var,upperdir=$scratch_root/var/upper,workdir=$scratch_root/var/work" \
          /sysroot/nix/var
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
      device = "/dev/disk/by-partlabel/${espLabel}";
      fsType = "vfat";
      # vfat defaults to 0755, making /boot and loader/random-seed
      # world-accessible to bootctl's random-seed check.
      options = [
        "fmask=0077"
        "dmask=0077"
      ];
    };
    "/var" = {
      device = "/dev/mapper/crypt-state";
      fsType = "ext4";
      options = [
        "noatime"
        "prjquota"
      ];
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
