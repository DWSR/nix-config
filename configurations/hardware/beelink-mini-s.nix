# Hardware profile: Beelink Mini S (Intel Celeron N5095A, Jasper Lake).
#
# Confirmed with `nixos-generate-config --show-hardware-config --no-filesystems`
# on the actual machine: x86_64 UEFI boot, Jasper Lake SATA AHCI, Realtek
# RTL8111/8168 (`r8169`) wired NIC, Intel 7265 (`iwlwifi`) wifi.
#
# A hardware profile states only what the machine *is*: platform, initrd and
# kernel modules, redistributable firmware, CPU microcode. It carries no
# hostname, mounts, firewall, packages, or host role. Host profiles import it
# (see ../hephaestus/default.nix) and disk images are built from it
# (see ./repart-image.nix), so one profile serves every host on this model.
{
  config,
  lib,
  modulesPath,
  ...
}:
{
  # Enables redistributable firmware (the r8169 NIC and iwlwifi firmware) and,
  # through the line below, the Intel CPU microcode.
  imports = [ (modulesPath + "/installer/scan/not-detected.nix") ];

  # All four are already in NixOS' default initrd module set, so this keeps the
  # generated inventory on record without changing the initrd derivation (an
  # unchanged initrd is substitutable, which matters when the image is built on
  # a macOS host whose case-insensitive store breaks `make-initrd-ng`).
  # `usb_storage` from the generated output is deliberately dropped: the box
  # boots its SATA SSD, so it is live-USB-only, and it is not a default module.
  boot.initrd.availableKernelModules = [
    "xhci_pci"
    "ahci"
    "usbhid"
    "sd_mod"
  ];
  boot.kernelModules = [ "kvm-intel" ];

  nixpkgs.hostPlatform = lib.mkDefault "x86_64-linux";
  hardware.cpu.intel.updateMicrocode = lib.mkDefault config.hardware.enableRedistributableFirmware;
}
