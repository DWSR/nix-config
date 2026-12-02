# Boot, disk, and Lima mount wiring for the fabro-vm NixOS guest.
#
# Exported by `flakes/fabro-vm/` (`nixosModules.boot`). The root guest
# (`configurations/fabro-vm/default.nix`) imports it and keeps the deployed
# bindings: the stationary `nixpkgs-image` kernel pin and the host-derived
# Lima virtiofs mount tags arrive through the NixOS system's specialArgs
# (`imageNixpkgs`, `limaVirtiofsTags`); the `rsync34` compatibility overlay
# stays at root with the rest of the guest package set.
#
# qcow-efi disk layout: ESP on vda1, root labeled nixos, grown to the
# Lima `disk` size by autoResize on first boot.
#
# Stationary kernel: `kernelPackages` comes from `imageNixpkgs` — the
# nixpkgs rev (flake input `nixpkgs-image`, 7c8764b7c7b09b34f632464276…,
# nixos-26.05 2026-10-08) from which nixos-lima v0.2.2 built its released
# image — and mirrors upstream's own kernel choice (`linuxPackages_latest`,
# the default-setting in their lima.nix). Nix identifies kernel instances
# by derivation hash, not version, so only that exact eval reproduces the
# image's own store path (h6wsprygzmqz5dmakpp0bymh6zrl9g9p-linux-7.2.9,
# verified) and a guest `nixos-rebuild` ships no kernel at all: no
# substitute download, no in-guest compile, no initrd churn — /run keeps
# the image's kernel. Historic note: 7.2.9 is NOT the 26.05 branch default
# (that's 6.18.55); only because upstream pinned linuxPackages_latest on
# this rev does the hash match. Tradeoff intentional: kernel updates
# unlock on nixos-lima image releases; bump `nixpkgs-image` in lockstep
# with them, never with the flake's main nixpkgs. Any patch recorded
# below (even one believed image-matching) invalidates the hash and
# reintroduces the churn; the stock config already covers what this
# guest needs (CONFIG_VIRTIO_FS=m autoloads for the Lima state share),
# so `kernelPatches` stays empty. History: linuxPackages_latest from the
# flake's own nixpkgs had no aarch64 cache entry and forced a from-source
# in-guest compile — which is why nixpkgs' rsync 3.5.0 regression (see
# the rsync34 overlay at root) bit this guest at all.
{
  lib,
  imageNixpkgs,
  limaVirtiofsTags,
  modulesPath,
  ...
}:
let
  # The state share's virtiofs tag: Lima derives it deterministically
  # from the expanded host location + the guest mountpoint
  # (lima pkg/limayaml/defaults.go MountTag), and the flake computes it
  # from the HOST's `virtualisation.limaVM.mounts` so this entry stays in
  # sync with the mount spec instead of hardcoding a hash.
  fabroStateTag = lib.findSingle (m: m.mountPoint == "/var/lib/fabro") null null limaVirtiofsTags;

  # nixpkgs 26.11 moved the boot-image name onto the kernel derivation;
  # the stationary 26.05 kernel predates the attribute. NixOS reads it
  # for `system.boot.loader.kernelFile`, and re-derives the kernel through
  # `override`, so attach the value there as well.
  stationaryKernelPackages = imageNixpkgs.linuxPackages_latest.extend (
    _final: prev: {
      kernel = prev.kernel // {
        target = "Image";
        override = args: prev.kernel.override args // { target = "Image"; };
      };
    }
  );
in
{
  imports = [
    (modulesPath + "/profiles/qemu-guest.nix")
  ];

  # A VM has no device tree; the stationary kernel also predates the
  # `buildDTBs` attribute the 26.11 module default reads.
  hardware.deviceTree.enable = false;

  boot = {
    kernelParams = [ "console=tty0" ];
    kernelPackages = stationaryKernelPackages;
    kernelPatches = [ ];

    loader.grub = {
      device = "nodev";
      efiSupport = true;
      efiInstallAsRemovable = true;
    };
  };
  fileSystems."/boot" = {
    device = lib.mkForce "/dev/vda1"; # /dev/disk/by-label/ESP
    fsType = "vfat";
  };
  fileSystems."/" = {
    device = "/dev/disk/by-label/nixos";
    autoResize = true;
    fsType = "ext4";
    options = [
      "noatime"
      "nodiratime"
      "discard"
    ];
  };
  # The state share: Lima's writable virtiofs share of the host's
  # ~/.local/state/fabro (tag computed from the mount spec — see the
  # fabroStateTag comment). Declared as a first-class fileSystems entry
  # because nixos-lima's lima-init only re-appends its fstab block at
  # BOOT: without this line, the first `nixos-rebuild switch` after
  # boot regenerates /etc/fstab without it, the fstab-generator drops
  # var-lib-fabro.mount, switch-to-configuration stops the share, and
  # the fabro service's ExecStartPre mkdir hits a bare root-owned
  # /var/lib/fabro under ProtectSystem=strict (the 2026-10-13 outage).
  # With the entry present, the generated fstab — and so the mount unit
  # text — is identical across switches and boots. Options must stay
  # exactly what lima-init derives from the Lima mount spec ("rw,
  # nofail", dump/pass 0) so the boot-time duplicate line from
  # lima-init's #LIMA-START block regenerates the identical unit.
  fileSystems."/var/lib/fabro" = {
    device = fabroStateTag.tag;
    fsType = "virtiofs";
    options = [
      "rw"
      "nofail"
    ];
    # Match lima-init's fstab line verbatim: dump/pass "0 0" rendered via
    # noCheck (virtiofs sees no fsck machinery either way).
    noCheck = true;
  };

  # The boot-time duplicate cleaner: with the fileSystems entry above,
  # nixos-lima's lima-init still appends its identical line inside its
  # #LIMA-START block, and duplicated fstab entries fail the
  # fstab-generator ("Duplicate entry in /etc/fstab"). Because the
  # mount is already up from the static entry by then, the transient
  # window is harmless; this postStart deletes just the lima-most
  # marker block — leaving exactly one identical entry — and reloads so
  # every later fstab-generator run (daemon-reload, switch) is clean.
  # Same fstab-edit mechanics lima-init itself uses (sed -i over the
  # symlink-hosted file); a later switch regenerates /etc/fstab with a
  # fresh symlink namespace anyway.
  systemd.services.lima-init.postStart = ''
    if grep -q '^#LIMA-START$' /etc/fstab; then
      sed -i '/^#LIMA-START$/,/^#LIMA-END$/d' /etc/fstab
      systemctl daemon-reload
    fi
  '';
}
