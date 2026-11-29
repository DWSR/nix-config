# Boot and platform assertions for the actual Fabro guest. The function takes
# the evaluated `nixosConfigurations.fabro-vm.config` and reads its stationary
# kernel package; `flake.nix` keeps the `fabro-vm-guest-eval` selector and
# concatenates this family with the remaining legacy assertions in its original
# order.
{ pkgs }:
{ guest }:
let
  inherit (pkgs) lib;
  kernelConfig = builtins.readFile guest.boot.kernelPackages.kernel.configfile;
in
[
  (lib.assertMsg
    (
      !builtins.any (patch: patch.name or "" == "virtio-fs") guest.boot.kernelPatches
      # `lib.hasInfix` overflows the evaluator stack on the multi-hundred-KB
      # kernel config, so use split instead.
      && builtins.length (builtins.split "CONFIG_VIRTIO_FS=m" kernelConfig) > 1
    )
    "fabro-vm: the stock kernel config must set CONFIG_VIRTIO_FS=m (the state share needs virtiofs) and the guest must not override the kernel derivation (a patch/extraConfig forces an in-guest source compile instead of a cache substitution)."
  )
]
