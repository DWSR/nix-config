# QEMU user-mode emulation for ARM build targets through binfmt_misc.
#
# The NixOS binfmt module registers the qemu-user interpreters, adds the
# emulated systems to nix.settings.extra-platforms, and exposes the static
# emulators to the build sandbox so Nix builds can run under them. Remote
# builder clients must advertise the same systems in their build-machine
# configuration.
_: {
  boot.kernelModules = [ "binfmt_misc" ];
  boot.binfmt = {
    emulatedSystems = [
      "aarch64-linux"
      "armv7l-linux"
    ];
    preferStaticEmulators = true;
  };
}
