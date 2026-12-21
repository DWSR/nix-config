# Lima guest defaults for a Linux builder VM.
#
# The portable role lives in ./linux-builder.nix; this module adds only what a
# Lima guest needs and a physical host must not carry: the nixos-lima
# guest-agent service, GRUB on the Lima ESP with its label-based fileSystems,
# and SSH on Lima's instance NICs (the nixos-lima image renames the NIC to
# eth0 during first-boot cloud-init; once the custom configuration takes over,
# the kernel's predictable name — enp0s1 on vz — is what the firewall sees, so
# both names are allowed). Import it beside ./linux-builder.nix.
_: {
  # Keep Lima's cidata initialization and guest-agent service after switching
  # from the nixos-lima base image to this host configuration.
  services.lima.enable = true;

  boot.loader.grub = {
    enable = true;
    device = "nodev";
    efiSupport = true;
    efiInstallAsRemovable = true;
    # The Lima ESP is only 249 MiB and GRUB copies a kernel plus initrd per
    # generation into /boot/kernels. Keep the menu and copies to the current
    # and previous generations so a deploy cannot fill the ESP.
    configurationLimit = 2;
  };
  fileSystems."/" = {
    device = "/dev/disk/by-label/nixos";
    fsType = "ext4";
  };
  fileSystems."/boot" = {
    device = "/dev/disk/by-label/ESP";
    fsType = "vfat";
  };

  networking.firewall.interfaces = {
    eth0.allowedTCPPorts = [ 22 ];
    enp0s1.allowedTCPPorts = [ 22 ];
  };
}
