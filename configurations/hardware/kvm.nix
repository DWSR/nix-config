# KVM hardware acceleration for the remote-builder role (NixOS VM tests and
# native virtualisation workloads).
#
# The Beelink's Intel CPU exposes `vmx`; nixos-facter also derives kvm-intel
# from the report, and NixOS advertises the `kvm` system feature by default.
# Pinning the module here keeps KVM explicit for this host. The default udev
# rule makes /dev/kvm mode 0666, and Nix exposes it inside the build sandbox
# when the `kvm` feature is present and the device exists.
_: {
  boot.kernelModules = [ "kvm-intel" ];
}
