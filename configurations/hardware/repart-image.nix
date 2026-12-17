# systemd-repart disk image layout for a host on a shared hardware profile.
#
# Import it from the host profile; the image is then
# `config.system.build.image` (`image.filePath` inside it) and no separate
# nixosConfiguration is needed. Layout, all GPT partitions:
#
#   esp        vfat,  label ESP,        512M  -> /boot  systemd-boot, loader.conf,
#                                                    one Type #1 entry for this
#                                                    generation, kernel, microcode
#                                                    and initrd
#   nix-store  ext4,  label nix-store,   64G  -> /nix/store  the system closure,
#                                                    copied from the store with
#                                                    nixStorePrefix = "/"
#   root       ext4,  label nixos,       2G   -> /  mount nodes, first-boot DB
#                                                    registration file; grown to
#                                                    fill the target disk on
#                                                    first boot (boot.growPartition
#                                                    + root autoResize)
#
# The builder is systemd-repart itself: no VM, no LKL, just
# `unshare --map-root-user fakeroot systemd-repart ...`, so the build host
# needs user namespaces. `sectorSize = 512` matches the 512-byte logical sector
# hardware.
{
  config,
  lib,
  modulesPath,
  pkgs,
  ...
}:
let
  # Registration data for the first-boot `nix-store --load-db`: the image copies
  # store paths as plain files, so nothing else registers them in the DB.
  closure = pkgs.closureInfo {
    rootPaths = [ config.system.build.toplevel ];
  };

  efiArch = pkgs.stdenv.hostPlatform.efiArch;
  systemdBootEfi = "${config.systemd.package}/lib/systemd/boot/efi/systemd-boot${efiArch}.efi";
  kernelFile = "${config.boot.kernelPackages.kernel}/${config.system.boot.loader.kernelFile}";
  initrdFile = "${config.system.build.initialRamdisk}/${config.system.boot.loader.initrdFile}";

  # CPU microcode (and any other prepends) stay separate on the ESP and are
  # listed before the real initrd, the way the stock bootloader install does.
  prepend = lib.imap0 (i: source: {
    target = "/EFI/nixos/initrd-prepend-${toString i}";
    inherit source;
  }) config.boot.initrd.prepend;

  timeout =
    if config.boot.loader.timeout == null then "menu-force" else toString config.boot.loader.timeout;

  loaderConf = pkgs.writeText "loader.conf" ''
    default nixos.conf
    timeout ${timeout}
  '';

  # Static first-generation entry. A later `nixos-rebuild switch` on the machine
  # rewrites loader.conf and the entries with the usual per-generation names
  # and cleans this one up (systemd-boot-builder removes loader/entries/nixos*).
  loaderEntry = pkgs.writeText "nixos.conf" ''
    title ${config.system.nixos.distroName} (${config.system.nixos.label})
    version Generation 1
    linux /EFI/nixos/kernel
    ${lib.concatMapStringsSep "\n" (p: "initrd ${p.target}") prepend}
    initrd /EFI/nixos/initrd
    options init=${config.system.build.toplevel}/init ${lib.concatStringsSep " " config.boot.kernelParams}
    sort-key nixos
  '';
in
{
  imports = [ (modulesPath + "/image/repart.nix") ];

  image.repart = {
    enable = true;
    name = "${config.networking.hostName}-image";
    sectorSize = 512;
    imageSize = "auto";

    # The raw image is mostly unallocated ext4 inside the fixed 64 GiB store
    # partition, so zstd shrinks the artifact to roughly the closure size. The
    # result is `<name>.raw.zst`: decompress before dd (or `zstdcat | dd`).
    compression = {
      enable = true;
      algorithm = "zstd";
    };

    partitions = {
      esp = {
        contents = {
          "/EFI/BOOT/BOOT${lib.toUpper efiArch}.EFI".source = systemdBootEfi;
          "/EFI/systemd/systemd-boot${efiArch}.efi".source = systemdBootEfi;
          "/loader/loader.conf".source = loaderConf;
          "/loader/entries/nixos.conf".source = loaderEntry;
          "/EFI/nixos/kernel".source = kernelFile;
          "/EFI/nixos/initrd".source = initrdFile;
        }
        // lib.listToAttrs (map (p: lib.nameValuePair p.target { source = "${p.source}"; }) prepend);
        repartConfig = {
          Type = "esp";
          Format = "vfat";
          Label = "ESP";
          SizeMinBytes = "512M";
          SizeMaxBytes = "512M";
        };
      };

      nix-store = {
        nixStorePrefix = "/";
        storePaths = [ config.system.build.toplevel ];
        repartConfig = {
          Type = "linux-generic";
          Format = "ext4";
          Label = "nix-store";
          SizeMinBytes = "64G";
          SizeMaxBytes = "64G";
        };
      };

      root = {
        contents = {
          "/nix-path-registration".source = "${closure}/registration";
        };
        repartConfig = {
          Type = "root";
          Format = "ext4";
          Label = "nixos";
          SizeMinBytes = "2G";
          # Only the actual mount points: MakeMountNodes marks the directory
          # 0000 + immutable so nothing can be written to it before it is
          # over-mounted. The rest of the root tree is built by NixOS
          # activation on first boot; /nix/var/... is on the root filesystem
          # (only /nix/store has its own partition).
          MakeMountNodes = [
            "/boot"
            "/nix/store"
          ];
          MakeDirectories = [
            "/etc"
            "/var"
            "/home"
            "/root"
            "/nix/var/nix/profiles"
          ];
        };
      };
    };
  };

  # The image copies store paths as plain files; nothing registered them in the
  # Nix database, so the first boot does that from the file baked into the root
  # partition and points the system profile at this generation (`nixos-rebuild`
  # expects that profile to exist).
  systemd.services.register-nix-paths = {
    description = "Register Nix store paths from the disk image";
    unitConfig = {
      DefaultDependencies = false;
      ConditionPathExists = "/nix-path-registration";
    };
    wantedBy = [ "sysinit.target" ];
    before = [
      "sysinit.target"
      "shutdown.target"
      "nix-daemon.socket"
      "nix-daemon.service"
    ];
    after = [ "local-fs.target" ];
    conflicts = [ "shutdown.target" ];
    restartIfChanged = false;
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
    };
    script = ''
      ${lib.getExe' config.nix.package.out "nix-store"} --load-db < /nix-path-registration
      rm /nix-path-registration

      # nixos-rebuild also requires a "system" profile
      ${lib.getExe' config.nix.package.out "nix-env"} -p /nix/var/nix/profiles/system --set /run/current-system
    '';
  };
}
