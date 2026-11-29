# Standalone evaluation fixture for the exported guest boot and image modules
# (flakes/fabro-vm/boot.nix and flakes/fabro-vm/image.nix). The modules are
# reusable area exports; this fixture instantiates them with neutral kernel and
# mount-tag values, so a broken export or a boot/image contract change fails
# here instead of only in the root guest evaluation.
{
  pkgs,
  nixpkgs,
}:
let
  inherit (pkgs) lib;

  fixtureMountTags = [
    {
      mountPoint = "/var/lib/fabro";
      tag = "fixture-fabro-state-tag";
    }
    {
      mountPoint = "/fixture-other";
      tag = "fixture-other-tag";
    }
  ];

  fixturePkgs = import nixpkgs { system = "aarch64-linux"; };
  expectedKernel = fixturePkgs.linuxPackages_latest;

  fixture =
    (nixpkgs.lib.nixosSystem {
      system = "aarch64-linux";
      specialArgs = {
        imageNixpkgs = { inherit (fixturePkgs) linuxPackages_latest; };
        limaVirtiofsTags = fixtureMountTags;
      };
      modules = [
        ../boot.nix
        ../image.nix
        {
          nixpkgs.pkgs = fixturePkgs;
          system.stateVersion = "26.05";

          # The root guest gets this unit from nixos-lima; the fixture only
          # needs a valid inert unit for the boot module's postStart merge.
          systemd.services.lima-init = {
            description = "fixture lima-init";
            serviceConfig.Type = "oneshot";
            script = "true";
          };
        }
      ];
    }).config;

  bootFs = fixture.fileSystems."/boot";
  rootFs = fixture.fileSystems."/";
  stateFs = fixture.fileSystems."/var/lib/fabro";
  cleaner = fixture.systemd.services.lima-init.postStart;
  image = fixture.system.build.qcow-efi;

  report = {
    kernelDrvPath = builtins.unsafeDiscardStringContext fixture.boot.kernelPackages.kernel.drvPath;
    kernelParams = fixture.boot.kernelParams;
    kernelPatches = fixture.boot.kernelPatches;
    grub = {
      device = fixture.boot.loader.grub.device;
      efiSupport = fixture.boot.loader.grub.efiSupport;
      efiInstallAsRemovable = fixture.boot.loader.grub.efiInstallAsRemovable;
    };
    initrdModules = fixture.boot.initrd.availableKernelModules;
    bootFileSystem = {
      inherit (bootFs) device fsType;
    };
    rootFileSystem = {
      inherit (rootFs)
        device
        fsType
        autoResize
        options
        ;
    };
    stateFileSystem = {
      inherit (stateFs)
        device
        fsType
        options
        noCheck
        ;
    };
    limaInitPostStart = cleaner;
    growPartition = fixture.boot.growPartition;
    imageDrvPath = builtins.unsafeDiscardStringContext image.drvPath;
    imageName = image.name;
  };
in
assert lib.assertMsg (report.kernelDrvPath == expectedKernel.kernel.drvPath)
  "boot-image-fixture: the boot module must use the supplied stationary kernel package (expected drvPath ${expectedKernel.kernel.drvPath}).";
assert lib.assertMsg (
  report.kernelPatches == [ ]
) "boot-image-fixture: the boot module must not patch the stationary kernel.";
assert lib.assertMsg (builtins.elem "console=tty0" report.kernelParams)
  "boot-image-fixture: the boot module must set the guest console kernel parameter.";
assert lib.assertMsg (builtins.elem "virtiofs" report.initrdModules)
  "boot-image-fixture: the boot module must import the qemu-guest profile (virtiofs initrd module).";
assert lib.assertMsg (
  report.grub.device == "nodev" && report.grub.efiSupport && report.grub.efiInstallAsRemovable
) "boot-image-fixture: the boot module must keep the removable-EFI GRUB layout.";
assert lib.assertMsg (
  report.bootFileSystem.device == "/dev/vda1" && report.bootFileSystem.fsType == "vfat"
) "boot-image-fixture: /boot must stay the ESP on /dev/vda1.";
assert lib.assertMsg (
  report.rootFileSystem.device == "/dev/disk/by-label/nixos"
  && report.rootFileSystem.fsType == "ext4"
  && report.rootFileSystem.autoResize
) "boot-image-fixture: / must stay the resizable ext4 root labeled nixos.";
assert lib.assertMsg (builtins.all (option: builtins.elem option report.rootFileSystem.options) [
  "noatime"
  "nodiratime"
  "discard"
]) "boot-image-fixture: / must keep the baseline mount options.";
assert lib.assertMsg
  (
    report.stateFileSystem.device == "fixture-fabro-state-tag"
    && report.stateFileSystem.fsType == "virtiofs"
    &&
      report.stateFileSystem.options == [
        "rw"
        "nofail"
      ]
    && report.stateFileSystem.noCheck
  )
  "boot-image-fixture: the state share fileSystem must use the supplied mount tag with the lima-init-compatible options.";
assert lib.assertMsg (
  lib.hasInfix "sed -i '/^#LIMA-START$/,/^#LIMA-END$/d' /etc/fstab" report.limaInitPostStart
  && lib.hasInfix "systemctl daemon-reload" report.limaInitPostStart
) "boot-image-fixture: the duplicate-fstab cleaner must stay attached to lima-init.";
assert lib.assertMsg report.growPartition
  "boot-image-fixture: the image module must grow the root partition into the assigned disk.";
assert lib.assertMsg (report.imageName == "nixos-disk-image")
  "boot-image-fixture: the image module must export system.build.qcow-efi (got ${report.imageName}).";
pkgs.runCommand "boot-image-fixture"
  {
    fixtureReport = pkgs.writeText "boot-image-fixture.json" (builtins.toJSON report);
  }
  ''
    cp "$fixtureReport" "$out"
  ''
