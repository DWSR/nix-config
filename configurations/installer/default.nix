# Dedicated live NixOS installer/flasher environment (x86_64 and aarch64).
#
# This is NOT any specific host configuration: it is a generic live
# environment with the NixOS installer tools, disk-flashing utilities, and
# Raspberry Pi tooling, built as a signed UEFI disk image by:
#
#   build-image installer --system <x86_64-linux|aarch64-linux> \
#     --pki-ref <op://vault/item> --output <path> --repo .
#
# The image uses a writable ext4 live root, signed systemd-boot and a signed
# UKI on the ESP, so it boots with the enrolled Secure Boot keys without
# touching any host's disk layout.
{
  modulesPath,
  pkgs,
  lib,
  ...
}:
let
  rpiEepromTools = pkgs.callPackage ./rpi-eeprom-tools.nix { };
in
{
  imports = [
    ../perlless
    (modulesPath + "/profiles/base.nix")
    (modulesPath + "/profiles/installation-device.nix")
  ];

  system.stateVersion = "26.11";
  networking.hostName = "nixos-installer";
  networking.useNetworkd = true;

  system.switch.enable = false;
  users.mutableUsers = false;
  # Perlless profile: avoid update-users-groups.pl in activation.
  services.userborn.enable = true;
  hardware.enableAllHardware = true;

  # Preset the live login so SSH works on first boot. The upstream
  # installation-device profile leaves the nixos account password empty.
  users.users.nixos.initialPassword = lib.mkForce "nixos";
  users.users.nixos.initialHashedPassword = lib.mkForce null;

  # The perlless profile forbids Perl in the installer closure. w3m ships
  # Perl CGI helpers and w3mman, which are not needed on the live image.
  nixpkgs.overlays = [
    (_: prev: {
      w3m-nographics = prev.w3m-nographics.overrideAttrs (old: {
        postInstall = (old.postInstall or "") + ''
          rm -f "$out/bin/w3mman" \
            "$out/libexec/w3m/xface2xpm" \
            "$out/libexec/w3m/cgi-bin/"*.cgi
        '';
      });
    })
  ];

  # Raspberry Pi EEPROM tooling ships redistributable firmware blobs.
  nixpkgs.config.allowUnfreePredicate =
    pkg:
    builtins.elem (lib.getName pkg) [
      "raspberrypi-eeprom"
    ];

  environment.systemPackages =
    with pkgs;
    [
      curl
      dosfstools
      dtc
      e2fsprogs
      gitMinimal # perlless profile: avoid git's Perl support
      libraspberrypi
      openssl
      picotool
      rpiboot
      rsync
      util-linux
      wget
      xz
      zstd
    ]
    ++ [ rpiEepromTools ];

  # The live disk image layout written by `build-image installer`.
  fileSystems = {
    "/" = {
      device = "/dev/disk/by-label/nixos-installer";
      fsType = "ext4";
    };
    "/boot" = {
      device = "/dev/disk/by-partlabel/ESP";
      fsType = "vfat";
      # Keep the ESP and bootctl's random-seed file root-only.
      options = [
        "fmask=0077"
        "dmask=0077"
      ];
    };
  };

  # No bootloader is installed by NixOS inside the live root; the ESP and UKI
  # are signed and assembled outside Nix by the image builder.
  boot.loader.grub.enable = false;
  boot.initrd = {
    availableKernelModules = [
      "xhci_pci"
      "ehci_pci"
      "ohci_pci"
      "uhci_hcd"
      "usb_storage"
      "uas"
      "sd_mod"
      "sr_mod"
      "vfat"
      "ext4"
    ];
    kernelModules = [
      "vfat"
      "ext4"
    ];
  };
  boot.kernelParams = [ "console=tty0" ];

  boot.tmp.useTmpfs = true;

  nix.settings.experimental-features = [
    "nix-command"
    "flakes"
  ];
}
